//! Calls: functions, methods, constructors, enum variants and built-ins,
//! with generic inference, named arguments and parameter passing modes.

use super::expr::{PathRes, is_place};
use super::*;
use crate::sema::collect::{implements, match_type};
use crate::syntax::ast::ExprKind as E;

pub(crate) enum MethodRes {
    Func { func: FuncId, gargs: Vec<GArg>, components: Vec<u32> },
    Iface { iface: IfaceId, index: u32, self_ty: TyId, iface_args: Vec<GArg> },
    Dyn { iface: IfaceId, index: u32 },
    Builtin(Builtin, TyId),
}

const BUILTIN_FUNCS: &[&str] = &["addr", "panic", "zeroed", "raw_span", "raw_str", "utf8_str", "volatile_load", "volatile_store"];

impl<'p> Checker<'p> {
    pub fn check_call(&mut self, callee: &ast::Expr, args: &[ast::Arg], span: Span, expected: Option<TyId>) -> Expr {
        // Explicit generic arguments: `max[i32](a, b)`, `memory.alloc[u8](n)`.
        let (callee, explicit) = match &callee.kind {
            E::Index(base, targs) if self.callee_is_generic(base) => (base.as_ref(), Some(targs.as_slice())),
            _ => (callee, None),
        };
        let explicit_tys: Option<Vec<GArg>> = explicit.map(|targs| {
            targs
                .iter()
                .map(|t| {
                    if let E::Int(v) = &t.kind {
                        return GArg::Const(*v as i128);
                    }
                    match super::super::collect::expr_to_type_expr(t) {
                        Some(te) => GArg::Ty(self.resolve_type(&te)),
                        None => {
                            let scope = self.fsr().type_scope.clone();
                            match Collector::new(self.p, self.diags).const_int(t, &scope) {
                                Some(v) => GArg::Const(v),
                                None => GArg::Ty(ERROR),
                            }
                        }
                    }
                })
                .collect()
        });
        if let E::Ident(name) = &callee.kind {
            if BUILTIN_FUNCS.contains(&name.as_str()) && self.lookup_value(name).is_none() {
                return self.builtin_call(name, explicit_tys, args, span);
            }
        }
        // `str.from_bytes(...)`-style built-in statics are not supported; use std functions.
        match &callee.kind {
            E::Ident(_) | E::Field(..) => {
                if let Some(res) = self.try_path(callee) {
                    return match res {
                        PathRes::Type(ty) => self.construct(ty, explicit_tys, args, span, expected),
                        PathRes::Module(_) => {
                            self.err("V0228", callee.span, "a module cannot be called", "module");
                            self.error_expr(span)
                        }
                    };
                }
            }
            _ => {}
        }
        if let E::Field(base, name) = &callee.kind {
            if let Some(res) = self.try_path(base) {
                return match res {
                    PathRes::Module(m) => self.module_call(m, name, explicit_tys, args, span, expected),
                    PathRes::Type(ty) => self.static_call(ty, name, explicit_tys, args, span, expected),
                };
            }
            let recv = self.check_expr(base, None);
            if recv.ty == ERROR {
                for a in args {
                    self.check_expr(&a.value, None);
                }
                return self.error_expr(span);
            }
            return self.method_call(recv, name, explicit_tys, args, span, expected);
        }
        if let E::Ident(name) = &callee.kind {
            match self.lookup_value(name) {
                Some(ValueRes::Symbol(Symbol::Func(f))) => return self.call_func(f, None, explicit_tys, Vec::new(), args, span, expected),
                Some(ValueRes::Local(_)) | Some(ValueRes::SelfField(_)) => {}
                None => {
                    // Calling a method of `self` without `self.` inside a method.
                    if let Some(self_l) = self.f.as_ref().and_then(|f| f.self_local) {
                        let self_ty = self.local(self_l).ty;
                        if self.resolve_method(self_ty, name).is_some() {
                            let recv = self.mk(ExprKind::Local(self_l), self_ty, callee.span);
                            let ident = ast::Ident { name: name.clone(), span: callee.span };
                            return self.method_call(recv, &ident, explicit_tys, args, span, expected);
                        }
                    }
                }
                _ => {}
            }
        }
        let f = self.check_expr(callee, None);
        if f.ty == ERROR {
            for a in args {
                self.check_expr(&a.value, None);
            }
            return self.error_expr(span);
        }
        if let TyKind::Func(ps, ret) = self.p.types.kind(f.ty).clone() {
            if args.len() != ps.len() {
                self.err("V0229", span, format!("expected {} argument(s), found {}", ps.len(), args.len()), "wrong number of arguments");
                return self.error_expr(span);
            }
            let mut out = Vec::new();
            for (a, p) in args.iter().zip(&ps) {
                let v = self.check_expr(&a.value, Some(*p));
                out.push(self.coerce(v, *p, a.value.span));
            }
            self.fs().effects.impure = true;
            return self.mk(ExprKind::CallPtr(Box::new(f), out), ret, span);
        }
        let tn = self.ty_name(f.ty);
        self.err("V0228", callee.span, format!("`{tn}` is not callable"), "not a function");
        self.error_expr(span)
    }

    /// A view type may instantiate a function's generic parameter when the
    /// parameter only occurs in read-only parameters: the view cannot be
    /// returned, stored through a `mut` parameter, or consumed.
    fn view_arg_allowed(&self, def: &FuncDef, g: ParamId) -> bool {
        let mentions = |t: TyId| self.p.types.mentions_param(t, g);
        // A bare `T` result can only come from the arguments, so the caller
        // tracks it like any other view derived from them.
        let bare = |t: TyId| match self.p.types.kind(t) {
            TyKind::Param(p) => *p == g,
            TyKind::Optional(inner) => matches!(self.p.types.kind(*inner), TyKind::Param(p) if *p == g),
            _ => false,
        };
        if (mentions(def.ret) && !bare(def.ret)) || def.error.is_some_and(mentions) {
            return false;
        }
        def.params.iter().all(|p| p.mode == ParamMode::Borrow || !mentions(p.ty))
    }

    fn callee_is_generic(&mut self, base: &ast::Expr) -> bool {
        match &base.kind {
            E::Ident(name) => {
                if BUILTIN_FUNCS.contains(&name.as_str()) && self.find_local(name).is_none() {
                    return true;
                }
                matches!(self.lookup_value(name), Some(ValueRes::Symbol(Symbol::Func(_) | Symbol::Adt(_) | Symbol::Alias(_))))
            }
            E::Field(b, name) => {
                if let Some(res) = self.try_path(b) {
                    return match res {
                        PathRes::Module(m) => matches!(self.p.modules[m.0 as usize].items.get(&name.name), Some((Symbol::Func(_) | Symbol::Adt(_), _))),
                        PathRes::Type(_) => true,
                    };
                }
                true
            }
            _ => false,
        }
    }

    fn module_call(&mut self, m: ModuleId, name: &ast::Ident, explicit: Option<Vec<GArg>>, args: &[ast::Arg], span: Span, expected: Option<TyId>) -> Expr {
        let here = self.module();
        let member = Collector::new(self.p, self.diags).module_member(m, &name.name, here);
        match member {
            Some(Ok(Symbol::Func(f))) => self.call_func(f, None, explicit, Vec::new(), args, span, expected),
            Some(Ok(Symbol::Adt(a))) => {
                let ty = self.p.types.intern(TyKind::Adt(a, Vec::new()));
                self.construct(ty, explicit, args, span, expected)
            }
            Some(Ok(_)) => {
                self.err("V0228", name.span, format!("`{}` is not a function", name.name), "not callable");
                self.error_expr(span)
            }
            Some(Err(_)) => {
                let full = self.p.modules[m.0 as usize].name.clone();
                let mname = full.rsplit("::").next().unwrap_or(&full).to_string();
                self.err("V0506", name.span, format!("`{}` is not visible outside module `{mname}`", name.name), "not visible here")
                    .help("mark it `public`, or `internal` to share it only within its package");
                self.error_expr(span)
            }
            None => {
                let mname = self.p.modules[m.0 as usize].name.clone();
                let candidates: Vec<String> = self.p.modules[m.0 as usize].items.keys().cloned().collect();
                let hint = crate::diag::suggest(&name.name, candidates.iter().map(|s| s.as_str())).map(|s| s.to_string());
                let d = self.err("V0507", name.span, format!("module `{mname}` has no function `{}`", name.name), "not found");
                if let Some(h) = hint {
                    d.help.push(format!("did you mean `{h}`?"));
                }
                for a in args {
                    self.check_expr(&a.value, None);
                }
                self.error_expr(span)
            }
        }
    }

    fn static_call(&mut self, ty: TyId, name: &ast::Ident, explicit: Option<Vec<GArg>>, args: &[ast::Arg], span: Span, expected: Option<TyId>) -> Expr {
        let Some((adt, _)) = self.p.adt_subst(ty) else {
            let tn = self.ty_name(ty);
            self.err("V0517", name.span, format!("`{tn}` has no function `{}`", name.name), "not found");
            return self.error_expr(span);
        };
        let def = self.p.adts[adt.0 as usize].clone();
        let gargs_known: Vec<GArg> = match self.p.types.kind(ty) {
            TyKind::Adt(_, a) => a.clone(),
            _ => Vec::new(),
        };
        if let Some(vi) = def.variants.iter().position(|v| v.name == name.name) {
            return self.construct_variant(adt, gargs_known, vi as u32, args, span, expected);
        }
        let func = def.methods.get(&name.name).copied().or_else(|| {
            // Static functions from interface implementations: `T.parse(...)`.
            self.p.impls.iter().find_map(|imp| {
                let mut s = HashMap::new();
                if match_type(&self.p.types, imp.target, ty, &imp.generics, &mut s) || matches!(self.p.types.kind(imp.target), TyKind::Adt(a, _) if *a == adt) {
                    imp.methods.get(&name.name).copied()
                } else {
                    None
                }
            })
        });
        let Some(func) = func else {
            let candidates: Vec<String> = def.methods.keys().cloned().chain(def.variants.iter().map(|v| v.name.clone())).collect();
            let hint = crate::diag::suggest(&name.name, candidates.iter().map(|s| s.as_str())).map(|s| s.to_string());
            let d = self.err("V0517", name.span, format!("type `{}` has no function `{}`", def.name, name.name), "not found");
            if let Some(h) = hint {
                d.help.push(format!("did you mean `{h}`?"));
            }
            for a in args {
                self.check_expr(&a.value, None);
            }
            return self.error_expr(span);
        };
        let fdef = self.p.funcs[func.0 as usize].clone();
        if fdef.receiver.is_some() {
            self.err("V0230", name.span, format!("`{}` is a method; call it on a value: `value.{}(...)`", name.name, name.name), "needs a receiver");
            return self.error_expr(span);
        }
        if !self.member_visible(adt, fdef.public, !fdef.public) {
            self.err("V0506", name.span, format!("`{}.{}` is private", def.name, name.name), "not visible here");
        }
        let owner_args = if gargs_known.len() == def.generics.len() { gargs_known } else { Vec::new() };
        self.call_func(func, None, explicit, owner_args, args, span, expected)
    }

    /// `T(...)`: calls `init`, or builds the structure from named or positional fields.
    /// Views cannot be generic arguments of a type: the value could outlive
    /// the memory they borrow.
    fn view_free_gargs(&mut self, gargs: &[GArg], span: Span) -> bool {
        for g in gargs {
            if let GArg::Ty(t) = g
                && *t != ERROR
                && self.p.is_view(*t)
            {
                let tn = self.ty_name(*t);
                self.err("V0301", span, format!("`{tn}` borrows memory and cannot be a generic argument"), "view type")
                    .help("store owned data instead (for example `String` instead of `str`)");
                return false;
            }
        }
        true
    }

    fn construct(&mut self, ty: TyId, explicit: Option<Vec<GArg>>, args: &[ast::Arg], span: Span, expected: Option<TyId>) -> Expr {
        let ty = match explicit {
            Some(gargs) => match self.p.types.kind(ty).clone() {
                TyKind::Adt(a, existing) if existing.is_empty() => {
                    let generics = self.p.adts[a.0 as usize].generics.clone();
                    if generics.len() != gargs.len() {
                        self.err(
                            "V0202",
                            span,
                            format!("expected {} generic argument(s), found {}", generics.len(), gargs.len()),
                            "wrong number of generic arguments",
                        );
                        return self.error_expr(span);
                    }
                    self.p.types.intern(TyKind::Adt(a, gargs))
                }
                _ => ty,
            },
            None => ty,
        };
        let Some((adt, _)) = self.p.adt_subst(ty) else {
            // Primitive conversions written as calls are not supported.
            let tn = self.ty_name(ty);
            self.err("V0228", span, format!("`{tn}` cannot be called"), "not a constructor").help(format!("convert with `value as {tn}`"));
            return self.error_expr(span);
        };
        let def = self.p.adts[adt.0 as usize].clone();
        let mut gargs: Vec<GArg> = match self.p.types.kind(ty) {
            TyKind::Adt(_, a) => a.clone(),
            _ => Vec::new(),
        };
        if gargs.len() != def.generics.len() {
            // Infer from the expected type when written without arguments.
            gargs = match expected.map(|e| self.p.types.kind(e).clone()) {
                Some(TyKind::Adt(ea, eargs)) if ea == adt => eargs,
                _ => Vec::new(),
            };
        }
        match &def.kind {
            AdtKind::Enum { .. } => {
                self.err("V0231", span, format!("enum `{}` is constructed through a variant: `{}.Variant`", def.name, def.name), "not a structure");
                return self.error_expr(span);
            }
            AdtKind::Distinct(inner) => {
                if args.len() != 1 || args[0].name.is_some() {
                    self.err("V0229", span, "a distinct type is built from one value", "expected one argument");
                    return self.error_expr(span);
                }
                let inner = *inner;
                let v = self.check_expr(&args[0].value, Some(inner));
                let v = self.coerce(v, inner, args[0].value.span);
                let ty = self.p.types.intern(TyKind::Adt(adt, Vec::new()));
                return self.mk(ExprKind::Cast(Box::new(v), CastKind::Distinct), ty, span);
            }
            AdtKind::Struct => {}
        }
        if !self.view_free_gargs(&gargs, span) {
            return self.error_expr(span);
        }
        if let Some(init) = def.init {
            let fdef = &self.p.funcs[init.0 as usize];
            if !self.member_visible(adt, fdef.public, !fdef.public) {
                self.err("V0506", span, format!("`{}.init` is private", def.name), "not visible here");
            }
            return self.call_func(init, None, None, gargs, args, span, expected);
        }
        if def.generics.len() != gargs.len() {
            let generics = def.generics.clone();
            // Infer generic arguments from named field values.
            let mut subst = HashMap::new();
            for a in args {
                if let Some(n) = &a.name {
                    if let Some(fd) = def.fields.iter().find(|f| f.name == n.name) {
                        let v = self.check_expr(&a.value, None);
                        let v = self.default_literal(v);
                        match_type(&self.p.types, fd.ty, v.ty, &generics, &mut subst);
                    }
                }
            }
            if generics.iter().all(|g| subst.contains_key(g)) {
                gargs = generics.iter().map(|g| subst[g]).collect();
                if !self.view_free_gargs(&gargs, span) {
                    return self.error_expr(span);
                }
            } else {
                self.err("V0232", span, format!("cannot infer the generic arguments of `{}`", def.name), "add them explicitly")
                    .help(format!("write `{}[...](...)`", def.name));
                return self.error_expr(span);
            }
        }
        let ty = self.p.types.intern(TyKind::Adt(adt, gargs.clone()));
        let subst: HashMap<ParamId, GArg> = def.generics.iter().copied().zip(gargs.iter().copied()).collect();
        let mut fields: Vec<Option<Expr>> = vec![None; def.fields.len()];
        let mut components: Vec<Option<Expr>> = vec![None; def.components.len()];
        let positional = args.iter().all(|a| a.name.is_none());
        if positional && !args.is_empty() {
            if !def.components.is_empty() {
                self.err("V0233", span, "a composite type is built with named fields", "positional arguments").help("name each value: `Rigidbody(mass: 1.0)`");
                return self.error_expr(span);
            }
            if args.len() != def.fields.len() {
                self.err("V0229", span, format!("`{}` has {} fields, found {} values", def.name, def.fields.len(), args.len()), "wrong number of values")
                    .help("name the fields to set only some of them: `Point(x: 1)`");
                return self.error_expr(span);
            }
        }
        for (i, a) in args.iter().enumerate() {
            let (index, is_component) = match &a.name {
                Some(n) => {
                    if let Some(fi) = def.fields.iter().position(|f| f.name == n.name) {
                        (fi, false)
                    } else if let Some(ci) =
                        def.components.iter().position(|c| matches!(self.p.types.kind(*c), TyKind::Adt(ca, _) if self.p.adts[ca.0 as usize].name == n.name))
                    {
                        (ci, true)
                    } else {
                        let candidates: Vec<String> = def.fields.iter().map(|f| f.name.clone()).collect();
                        let hint = crate::diag::suggest(&n.name, candidates.iter().map(|s| s.as_str())).map(|s| s.to_string());
                        // A field of a `with` component is set through the component.
                        let owner = def.components.iter().find_map(|c| match self.p.types.kind(*c) {
                            TyKind::Adt(ca, _) => {
                                let cdef = &self.p.adts[ca.0 as usize];
                                cdef.fields.iter().any(|f| f.name == n.name).then(|| cdef.name.clone())
                            }
                            _ => None,
                        });
                        let d = self.err("V0518", n.span, format!("`{}` has no field `{}`", def.name, n.name), "unknown field");
                        if let Some(c) = owner {
                            d.help.push(format!("`{}` belongs to the component `{c}`: write `{c}: {c}({}: ...)`", n.name, n.name));
                        } else if let Some(h) = hint {
                            d.help.push(format!("did you mean `{h}`?"));
                        }
                        continue;
                    }
                }
                None => (i, false),
            };
            if is_component {
                let cty = self.p.types.subst(def.components[index], &subst);
                let v = self.check_expr(&a.value, Some(cty));
                let v = self.coerce_owned(v, cty, a.value.span);
                components[index] = Some(v);
                continue;
            }
            let fd = def.fields[index].clone();
            if !self.member_visible(adt, fd.public, fd.private) {
                self.err("V0506", a.value.span, format!("field `{}` of `{}` is private", fd.name, def.name), "cannot be set here")
                    .help("use the type's `init` or a constructor function");
            }
            if fields[index].is_some() {
                self.err("V0234", a.value.span, format!("field `{}` is set twice", fd.name), "duplicate");
            }
            let fty = self.p.types.subst(fd.ty, &subst);
            let v = self.check_expr(&a.value, Some(fty));
            let v = self.coerce_owned(v, fty, a.value.span);
            fields[index] = Some(v);
        }
        let mut out_fields = Vec::new();
        for (i, f) in fields.into_iter().enumerate() {
            let fd = &def.fields[i];
            let fty = self.p.types.subst(fd.ty, &subst);
            out_fields.push(match f {
                Some(v) => v,
                None => match &fd.default {
                    Some(d) => d.clone(),
                    None => {
                        if !self.has_zero(fty) {
                            let (fname, tn) = (fd.name.clone(), self.ty_name(fty));
                            self.err("V0235", span, format!("field `{fname}` of type `{tn}` must be given a value"), "missing field")
                                .help("this type has no zero value");
                        }
                        self.mk(ExprKind::Builtin(Builtin::Zeroed(fty), Vec::new()), fty, span)
                    }
                },
            });
        }
        let mut out_components = Vec::new();
        for (i, c) in components.into_iter().enumerate() {
            out_components.push(match c {
                Some(v) => v,
                None => {
                    let cty = self.p.types.subst(def.components[i], &subst);
                    self.default_struct_value(cty, span)
                }
            });
        }
        self.mk(ExprKind::Struct { adt, gargs, fields: out_fields, components: out_components }, ty, span)
    }

    /// Types that can be zero-initialized: everything except function values and tasks.
    pub fn has_zero(&self, ty: TyId) -> bool {
        !matches!(self.p.types.kind(ty), TyKind::Func(..) | TyKind::Task(_) | TyKind::Ref(_) | TyKind::Dyn(_))
    }

    fn construct_variant(&mut self, adt: AdtId, mut gargs: Vec<GArg>, vi: u32, args: &[ast::Arg], span: Span, expected: Option<TyId>) -> Expr {
        let def = self.p.adts[adt.0 as usize].clone();
        let v = def.variants[vi as usize].clone();
        if gargs.len() != def.generics.len() {
            gargs = match expected.map(|e| self.p.types.kind(e).clone()) {
                Some(TyKind::Adt(ea, eargs)) if ea == adt => eargs,
                _ => Vec::new(),
            };
        }
        let mut subst: HashMap<ParamId, GArg> = def.generics.iter().copied().zip(gargs.iter().copied()).collect();
        if v.fields.len() != args.len() {
            self.err("V0229", span, format!("variant `{}` has {} field(s), found {}", v.name, v.fields.len(), args.len()), "wrong number of values");
            return self.error_expr(span);
        }
        let mut out = vec![None; v.fields.len()];
        for (i, a) in args.iter().enumerate() {
            let index = match &a.name {
                Some(n) => match v.fields.iter().position(|(fname, _)| fname.as_deref() == Some(n.name.as_str())) {
                    Some(x) => x,
                    None => {
                        self.err("V0518", n.span, format!("variant `{}` has no field `{}`", v.name, n.name), "unknown field");
                        continue;
                    }
                },
                None => i,
            };
            let fty = v.fields[index].1;
            let needs_infer = self.p.types.has_params(fty) && def.generics.iter().any(|g| !subst.contains_key(g));
            let val = if needs_infer {
                let val = self.check_expr(&a.value, None);
                let val = self.default_literal(val);
                match_type(&self.p.types, fty, val.ty, &def.generics, &mut subst);
                val
            } else {
                let fty = self.p.types.subst(fty, &subst);
                self.check_expr(&a.value, Some(fty))
            };
            out[index] = Some(val);
        }
        if def.generics.iter().any(|g| !subst.contains_key(g)) {
            self.err("V0232", span, format!("cannot infer the generic arguments of `{}`", def.name), "add a type annotation");
            return self.error_expr(span);
        }
        let gargs: Vec<GArg> = def.generics.iter().map(|g| subst[g]).collect();
        let mut fields = Vec::new();
        for (i, val) in out.into_iter().enumerate() {
            let fty = self.p.types.subst(v.fields[i].1, &subst);
            let val = val.unwrap_or_else(|| self.error_expr(span));
            let s = val.span;
            fields.push(self.coerce_owned(val, fty, s));
        }
        let ty = self.p.types.intern(TyKind::Adt(adt, gargs.clone()));
        self.mk(ExprKind::Variant { adt, gargs, variant: vi, fields }, ty, span)
    }

    // ----- methods -------------------------------------------------------

    pub fn resolve_method(&mut self, recv_ty: TyId, name: &str) -> Option<MethodRes> {
        let ty = self.p.strip_ref(recv_ty);
        let kind = self.p.types.kind(ty).clone();
        let builtin = match (&kind, name) {
            (TyKind::Str | TyKind::Span(_) | TyKind::Array(..), "len") => Some((Builtin::Len, USIZE)),
            (TyKind::Str, "bytes") => Some((Builtin::StrBytes, self.p.types.span(U8))),
            (TyKind::Str, "as_ptr") => Some((Builtin::AsPtr, self.p.types.ptr(U8))),
            (TyKind::Str, "compare") => Some((Builtin::StrCompare, I32)),
            (TyKind::Span(e) | TyKind::Array(e, _), "as_ptr") => Some((Builtin::AsPtr, self.p.types.ptr(*e))),
            (TyKind::Optional(e), "unwrap") => Some((Builtin::Unwrap, *e)),
            (TyKind::Optional(_), "is_some") => Some((Builtin::IsSome, BOOL)),
            (TyKind::Optional(_), "is_none") => Some((Builtin::IsNone, BOOL)),
            (TyKind::Result(t, _), "unwrap") => Some((Builtin::Unwrap, *t)),
            (TyKind::Result(..), "is_ok") => Some((Builtin::IsOk, BOOL)),
            (TyKind::Result(..), "is_err") => Some((Builtin::IsErr, BOOL)),
            (TyKind::Ptr(_), "is_null") => Some((Builtin::PtrIsNull, BOOL)),
            (TyKind::Ptr(_), "offset") => Some((Builtin::PtrOffset, ty)),
            _ => None,
        };
        if let Some((b, t)) = builtin {
            return Some(MethodRes::Builtin(b, t));
        }
        match &kind {
            TyKind::Adt(a, args) => {
                let def = self.p.adts[a.0 as usize].clone();
                if let Some(f) = def.methods.get(name) {
                    return Some(MethodRes::Func { func: *f, gargs: args.clone(), components: Vec::new() });
                }
                // Promoted methods from components (shallowest first).
                for (ci, c) in def.components.iter().enumerate() {
                    let (_, subst) = self.p.adt_subst(ty).unwrap();
                    let cty = self.p.types.subst(*c, &subst);
                    if let Some(MethodRes::Func { func, gargs, mut components }) = self.resolve_method(cty, name) {
                        components.insert(0, ci as u32);
                        return Some(MethodRes::Func { func, gargs, components });
                    }
                }
            }
            TyKind::Param(p) => {
                let bounds = self.p.params[p.0 as usize].bounds.clone();
                for b in bounds {
                    let methods = self.p.ifaces[b.0 as usize].methods.clone();
                    if let Some(i) = methods.iter().position(|m| self.p.funcs[m.0 as usize].name == name) {
                        return Some(MethodRes::Iface { iface: b, index: i as u32, self_ty: ty, iface_args: Vec::new() });
                    }
                }
                return None;
            }
            TyKind::Dyn(i) => {
                let methods = self.p.ifaces[i.0 as usize].methods.clone();
                if let Some(idx) = methods.iter().position(|m| self.p.funcs[m.0 as usize].name == name) {
                    return Some(MethodRes::Dyn { iface: *i, index: idx as u32 });
                }
                return None;
            }
            _ => {}
        }
        // Methods of interface implementations for this type.
        for imp in self.p.impls.clone() {
            if imp.iface.0 == u32::MAX {
                continue;
            }
            let mut subst = HashMap::new();
            if match_type(&self.p.types, imp.target, ty, &imp.generics, &mut subst) {
                if let Some(f) = imp.methods.get(name) {
                    let gargs = self.p.method_gargs(*f, ty);
                    return Some(MethodRes::Func { func: *f, gargs, components: Vec::new() });
                }
                // A default method of the interface that the impl does not override.
                if imp.iface_args.is_empty() {
                    let iface = &self.p.ifaces[imp.iface.0 as usize];
                    if let Some(i) = iface.methods.iter().enumerate().position(|(k, m)| iface.defaults[k] && self.p.funcs[m.0 as usize].name == name) {
                        return Some(MethodRes::Iface { iface: imp.iface, index: i as u32, self_ty: ty, iface_args: Vec::new() });
                    }
                }
            }
        }
        None
    }

    fn method_call(&mut self, recv: Expr, name: &ast::Ident, explicit: Option<Vec<GArg>>, args: &[ast::Arg], span: Span, expected: Option<TyId>) -> Expr {
        let Some(res) = self.resolve_method(recv.ty, &name.name) else {
            // A field holding a function value: `(obj.callback)(x)` is written `obj.callback(x)`.
            let tn = self.ty_name(recv.ty);
            let mut candidates: Vec<String> = Vec::new();
            if let Some((a, _)) = self.p.adt_subst(recv.ty) {
                candidates.extend(self.p.adts[a.0 as usize].methods.keys().cloned());
            }
            let hint = crate::diag::suggest(&name.name, candidates.iter().map(|s| s.as_str())).map(|s| s.to_string());
            let is_param = matches!(self.p.types.kind(recv.ty), TyKind::Param(_));
            let d = self.err("V0236", name.span, format!("`{tn}` has no method `{}`", name.name), "unknown method");
            if let Some(h) = hint {
                d.help.push(format!("did you mean `{h}`?"));
            } else if is_param {
                d.help.push("add an interface bound to the generic parameter that declares this method".into());
            }
            for a in args {
                self.check_expr(&a.value, None);
            }
            return self.error_expr(span);
        };
        match res {
            MethodRes::Builtin(b, ty) => self.builtin_method(b, ty, recv, args, span),
            MethodRes::Func { func, gargs, components } => {
                let fdef = self.p.funcs[func.0 as usize].clone();
                if fdef.receiver.is_none() {
                    self.err("V0230", name.span, format!("`{}` is a static function; call it on the type", name.name), "no receiver");
                    return self.error_expr(span);
                }
                if let Some(owner) = fdef.owner {
                    if !self.member_visible(owner, fdef.public, !fdef.public) {
                        self.err("V0506", name.span, format!("method `{}` is private", name.name), "not visible here");
                    }
                }
                let mut recv = self.auto_deref(recv);
                for ci in components {
                    let s = recv.span;
                    recv = self.component_expr(recv, ci, s);
                }
                self.call_func(func, Some(recv), explicit, gargs, args, span, expected)
            }
            MethodRes::Iface { iface, index, self_ty, iface_args } => {
                let method = self.p.ifaces[iface.0 as usize].methods[index as usize];
                let fdef = self.p.funcs[method.0 as usize].clone();
                let recv = self.auto_deref(recv);
                self.check_receiver(&recv, fdef.receiver.unwrap_or(ParamMode::Borrow), name.span);
                let mut subst: HashMap<ParamId, GArg> = HashMap::new();
                subst.insert(self.p.ifaces[iface.0 as usize].self_param, GArg::Ty(self_ty));
                let checked = self.check_args(&fdef, args, &mut subst, span, &[]);
                let Some(out) = checked else { return self.error_expr(span) };
                let ret = self.ret_type(&fdef, &subst);
                let mut all = vec![recv];
                all.extend(out);
                self.mk(ExprKind::CallIface { iface, method: index, self_ty, iface_args, args: all }, ret, span)
            }
            MethodRes::Dyn { iface, index } => {
                let method = self.p.ifaces[iface.0 as usize].methods[index as usize];
                let fdef = self.p.funcs[method.0 as usize].clone();
                if fdef.receiver == Some(ParamMode::Own) {
                    self.err("V0237", name.span, "consuming methods cannot be called through `dyn`", "consumes self");
                }
                let mut subst = HashMap::new();
                let self_param = self.p.ifaces[iface.0 as usize].self_param;
                subst.insert(self_param, GArg::Ty(recv.ty));
                let Some(out) = self.check_args(&fdef, args, &mut subst, span, &[]) else { return self.error_expr(span) };
                let ret = self.ret_type(&fdef, &subst);
                let mut all = vec![recv];
                all.extend(out);
                self.mk(ExprKind::CallDyn { iface, method: index, args: all }, ret, span)
            }
        }
    }

    fn builtin_method(&mut self, b: Builtin, ty: TyId, recv: Expr, args: &[ast::Arg], span: Span) -> Expr {
        let recv = self.auto_deref(recv);
        let expect_args = match b {
            Builtin::StrCompare | Builtin::PtrOffset => 1,
            _ => 0,
        };
        if args.len() != expect_args {
            self.err("V0229", span, format!("expected {expect_args} argument(s), found {}", args.len()), "wrong number of arguments");
            return self.error_expr(span);
        }
        // Unwrapping a payload that owns resources moves it out of the receiver.
        let recv = if b == Builtin::Unwrap && self.p.needs_drop(ty) { self.consume(recv) } else { recv };
        let mut all = vec![recv];
        match b {
            Builtin::StrCompare => {
                let v = self.check_expr(&args[0].value, Some(STR));
                let v = self.coerce(v, STR, args[0].value.span);
                all.push(v);
            }
            Builtin::PtrOffset => {
                if self.fsr().unsafe_depth == 0 {
                    self.err("V0803", span, "pointer arithmetic requires `unsafe`", "unsafe operation");
                }
                let v = self.check_expr(&args[0].value, Some(ISIZE));
                let v = self.coerce(v, ISIZE, args[0].value.span);
                all.push(v);
            }
            Builtin::AsPtr => {}
            _ => {}
        }
        self.mk(ExprKind::Builtin(b, all), ty, span)
    }

    fn builtin_call(&mut self, name: &str, explicit: Option<Vec<GArg>>, args: &[ast::Arg], span: Span) -> Expr {
        let ty_arg = |c: &mut Self| -> Option<TyId> {
            match explicit.as_deref() {
                Some([GArg::Ty(t)]) => Some(*t),
                _ => {
                    c.err("V0216", span, format!("`{name}` needs one type argument: `{name}[T](...)`"), "missing type argument");
                    None
                }
            }
        };
        let argc = |c: &mut Self, n: usize| -> bool {
            if args.len() != n {
                c.err("V0229", span, format!("`{name}` takes {n} argument(s), found {}", args.len()), "wrong number of arguments");
                false
            } else {
                true
            }
        };
        match name {
            "addr" => {
                if !argc(self, 1) {
                    return self.error_expr(span);
                }
                let place = self.check_expr(&args[0].value, None);
                if !is_place(&place) {
                    self.err("V0304", args[0].value.span, "`addr` needs a place", "not a place");
                    return self.error_expr(span);
                }
                let place = self.auto_deref(place);
                if let Some(root) = place_root(&place) {
                    self.fs().info[root.0 as usize].changed = true;
                }
                let ty = self.p.types.ptr(place.ty);
                self.mk(ExprKind::Builtin(Builtin::Addr, vec![place]), ty, span)
            }
            "panic" => {
                if !argc(self, 1) {
                    return self.error_expr(span);
                }
                let m = self.check_expr(&args[0].value, Some(STR));
                let m = self.coerce(m, STR, args[0].value.span);
                self.mk(ExprKind::Builtin(Builtin::Panic, vec![m]), NEVER, span)
            }
            "zeroed" => {
                let Some(t) = ty_arg(self) else { return self.error_expr(span) };
                if !argc(self, 0) {
                    return self.error_expr(span);
                }
                if !self.has_zero(t) {
                    let tn = self.ty_name(t);
                    self.err("V0235", span, format!("`{tn}` has no zero value"), "no zero value");
                }
                self.mk(ExprKind::Builtin(Builtin::Zeroed(t), Vec::new()), t, span)
            }
            "raw_span" | "raw_str" => {
                if self.fsr().unsafe_depth == 0 {
                    self.err("V0803", span, format!("`{name}` requires `unsafe`"), "unchecked construction")
                        .help("the caller guarantees the pointer is valid for `len` elements");
                }
                if !argc(self, 2) {
                    return self.error_expr(span);
                }
                let (elem, b, result) = if name == "raw_str" {
                    (U8, Builtin::StrFromRaw, STR)
                } else {
                    let Some(t) = ty_arg(self) else { return self.error_expr(span) };
                    (t, Builtin::SpanFromRaw, self.p.types.span(t))
                };
                let pty = self.p.types.ptr(elem);
                let p = self.check_expr(&args[0].value, Some(pty));
                let p = self.coerce(p, pty, args[0].value.span);
                let n = self.check_expr(&args[1].value, Some(USIZE));
                let n = self.coerce(n, USIZE, args[1].value.span);
                self.mk(ExprKind::Builtin(b, vec![p, n]), result, span)
            }
            "utf8_str" => {
                if !argc(self, 1) {
                    return self.error_expr(span);
                }
                let sty = self.p.types.span(U8);
                let v = self.check_expr(&args[0].value, Some(sty));
                let v = self.coerce(v, sty, args[0].value.span);
                let ty = self.p.types.optional(STR);
                self.mk(ExprKind::Builtin(Builtin::StrFromBytes, vec![v]), ty, span)
            }
            "volatile_load" | "volatile_store" => {
                if self.fsr().unsafe_depth == 0 {
                    self.err("V0803", span, format!("`{name}` requires `unsafe`"), "raw memory access");
                }
                let Some(t) = ty_arg(self) else { return self.error_expr(span) };
                let pty = self.p.types.ptr(t);
                let n = if name == "volatile_load" { 1 } else { 2 };
                if !argc(self, n) {
                    return self.error_expr(span);
                }
                let p = self.check_expr(&args[0].value, Some(pty));
                let p = self.coerce(p, pty, args[0].value.span);
                let mut all = vec![p];
                if n == 2 {
                    let v = self.check_expr(&args[1].value, Some(t));
                    all.push(self.coerce(v, t, args[1].value.span));
                }
                self.fs().effects.impure = true;
                let (b, ty) = if n == 1 { (Builtin::VolatileLoad, t) } else { (Builtin::VolatileStore, VOID) };
                self.mk(ExprKind::Builtin(b, all), ty, span)
            }
            _ => self.error_expr(span),
        }
    }

    // ----- function calls ------------------------------------------------

    pub fn call_ret_type(&mut self, func: FuncId, owner_args: &[GArg], fn_args: &[GArg]) -> TyId {
        let def = self.p.funcs[func.0 as usize].clone();
        let mut subst = self.owner_subst(&def, owner_args);
        for (g, a) in def.generics.iter().zip(fn_args) {
            subst.insert(*g, *a);
        }
        self.ret_type(&def, &subst)
    }

    /// Binds the receiver-level generic parameters (impl or owner generics) of `def`.
    fn owner_subst(&self, def: &FuncDef, owner_args: &[GArg]) -> HashMap<ParamId, GArg> {
        let prefix = match (def.impl_of, def.owner) {
            (Some(i), _) => self.p.impls[i.0 as usize].generics.clone(),
            (None, Some(a)) => self.p.adts[a.0 as usize].generics.clone(),
            _ => Vec::new(),
        };
        prefix.into_iter().zip(owner_args.iter().copied()).collect()
    }

    pub fn ret_type(&mut self, def: &FuncDef, subst: &HashMap<ParamId, GArg>) -> TyId {
        let ret = self.p.types.subst(def.ret, subst);
        match def.error {
            Some(e) => {
                let e = self.p.types.subst(e, subst);
                self.p.types.intern(TyKind::Result(ret, e))
            }
            None => ret,
        }
    }

    pub fn check_receiver(&mut self, recv: &Expr, mode: ParamMode, span: Span) {
        match mode {
            ParamMode::Mut => self.require_mutable(recv, span, "call a mutating method on"),
            ParamMode::Own | ParamMode::Borrow => {}
        }
    }

    /// Checks a call of `func` with an optional receiver. `owner_args` are the
    /// generic arguments of the receiver's type.
    #[allow(clippy::too_many_arguments)]
    pub fn call_func(
        &mut self,
        func: FuncId,
        recv: Option<Expr>,
        explicit: Option<Vec<GArg>>,
        owner_args: Vec<GArg>,
        args: &[ast::Arg],
        span: Span,
        expected: Option<TyId>,
    ) -> Expr {
        let def = self.p.funcs[func.0 as usize].clone();
        if def.is_unsafe && self.fsr().unsafe_depth == 0 {
            let what = if def.is_extern { "an `extern` function" } else { "an `unsafe` function" };
            self.err("V0804", span, format!("calling {what} requires `unsafe`"), format!("`{}` is not checked by the compiler", def.name))
                .help("wrap the call in `unsafe [ ... ]` after making sure its requirements hold, or call a safe wrapper from the standard library");
        }
        if def.is_unsafe || def.is_extern {
            self.fs().effects.impure = true;
        }
        let mut subst = self.owner_subst(&def, &owner_args);
        if let (Some(owner), None) = (def.owner, def.impl_of) {
            let og = self.p.adts[owner.0 as usize].generics.clone();
            if owner_args.is_empty() && !og.is_empty() {
                // Static call on a generic type without arguments: infer from the expected type.
                if let Some(TyKind::Adt(ea, eargs)) = expected.map(|e| self.p.types.kind(e).clone()) {
                    if ea == owner {
                        for (g, a) in og.iter().zip(eargs) {
                            subst.insert(*g, a);
                        }
                    }
                }
            }
        }
        if let Some(gargs) = &explicit {
            if gargs.len() != def.generics.len() {
                self.err(
                    "V0202",
                    span,
                    format!("`{}` takes {} generic argument(s), found {}", def.name, def.generics.len(), gargs.len()),
                    "wrong number of generic arguments",
                );
                return self.error_expr(span);
            }
            for (g, a) in def.generics.iter().zip(gargs) {
                subst.insert(*g, *a);
            }
        }
        // Receiver mode.
        let recv = match recv {
            Some(r) => {
                let mode = def.receiver.unwrap_or(ParamMode::Borrow);
                self.check_receiver(&r, mode, span);
                Some(if mode == ParamMode::Own { self.consume(r) } else { r })
            }
            None => None,
        };
        let mut all_vars: Vec<ParamId> = def.generics.clone();
        all_vars.extend(self.p.func_prefix_generics(func));
        let Some(out) = self.check_args(&def, args, &mut subst, span, &all_vars) else { return self.error_expr(span) };
        // Bounds.
        for g in &def.generics {
            let Some(GArg::Ty(t)) = subst.get(g).copied() else {
                if self.p.params[g.0 as usize].const_ty.is_none() || !subst.contains_key(g) {
                    let gn = self.p.params[g.0 as usize].name.clone();
                    self.err("V0232", span, format!("cannot infer generic parameter `{gn}` of `{}`", def.name), "add explicit type arguments")
                        .help(format!("write `{}[...](...)`", def.name));
                    return self.error_expr(span);
                }
                continue;
            };
            if self.p.is_view(t) && !self.view_arg_allowed(&def, *g) {
                let tn = self.ty_name(t);
                let gn = self.p.params[g.0 as usize].name.clone();
                self.err("V0301", span, format!("`{tn}` borrows memory and cannot be used for `{gn}` here"), "view type").help(format!(
                    "a view can only be a generic argument when `{gn}` appears just in read-only parameters, so the view cannot escape the call"
                ));
            }
            for b in self.p.params[g.0 as usize].bounds.clone() {
                if !implements(self.p, t, b) {
                    let (tn, bn, gn) = (self.ty_name(t), self.p.ifaces[b.0 as usize].name.clone(), self.p.params[g.0 as usize].name.clone());
                    self.err("V0207", span, format!("`{tn}` does not implement `{bn}`"), format!("required by `{gn}: {bn}` in `{}`", def.name))
                        .help(format!("add `impl {bn} for {tn} [ ... ]`"));
                }
            }
        }
        let ret = self.ret_type(&def, &subst);
        let fn_gargs: Vec<GArg> = def.generics.iter().map(|g| subst.get(g).copied().unwrap_or(GArg::Ty(ERROR))).collect();
        let owner_gargs: Vec<GArg> = self.p.func_prefix_generics(func).iter().map(|g| subst.get(g).copied().unwrap_or(GArg::Ty(ERROR))).collect();
        let mut gargs = owner_gargs;
        gargs.extend(fn_gargs);
        let mut all = Vec::new();
        if let Some(r) = recv {
            all.push(r);
        }
        all.extend(out);
        // Exclusivity: a value passed as `mut` cannot appear in any other argument.
        self.check_exclusive_args(&def, &all, span);
        self.mk(ExprKind::Call { func, gargs, args: all }, ret, span)
    }

    /// Checks arguments against parameters, inferring generic parameters into `subst`.
    pub fn check_args(&mut self, def: &FuncDef, args: &[ast::Arg], subst: &mut HashMap<ParamId, GArg>, span: Span, vars: &[ParamId]) -> Option<Vec<Expr>> {
        // Order arguments by parameter.
        let mut ordered: Vec<Option<&ast::Arg>> = vec![None; def.params.len()];
        let mut ok = true;
        for (i, a) in args.iter().enumerate() {
            let index = match &a.name {
                Some(n) => match def.params.iter().position(|p| p.name == n.name) {
                    Some(x) => x,
                    None => {
                        let hint = crate::diag::suggest(&n.name, def.params.iter().map(|p| p.name.as_str())).map(|s| s.to_string());
                        let d = self.err("V0238", n.span, format!("`{}` has no parameter `{}`", def.name, n.name), "unknown parameter");
                        if let Some(h) = hint {
                            d.help.push(format!("did you mean `{h}`?"));
                        }
                        ok = false;
                        continue;
                    }
                },
                None => {
                    if args[..i].iter().any(|x| x.name.is_some()) {
                        self.err("V0238", a.value.span, "positional arguments must come before named arguments", "positional after named");
                        ok = false;
                    }
                    i
                }
            };
            if index >= ordered.len() {
                self.err("V0229", a.value.span, format!("`{}` takes {} argument(s), found {}", def.name, def.params.len(), args.len()), "extra argument");
                return None;
            }
            if ordered[index].is_some() {
                self.err("V0238", a.value.span, format!("parameter `{}` is given twice", def.params[index].name), "duplicate argument");
                ok = false;
            }
            ordered[index] = Some(a);
        }
        if let Some(missing) = ordered.iter().position(|a| a.is_none()) {
            if ok {
                let names: Vec<String> = def.params.iter().zip(&ordered).filter(|(_, a)| a.is_none()).map(|(p, _)| format!("`{}`", p.name)).collect();
                let p = &def.params[missing];
                let tn = self.p.ty_name(p.ty);
                self.err("V0229", span, format!("missing argument {} for `{}`", names.join(", "), def.name), format!("expected `{}: {tn}`", p.name));
            }
            return None;
        }
        if !ok {
            return None;
        }
        // First pass: check arguments, inferring generics.
        let mut checked: Vec<Option<Expr>> = vec![None; def.params.len()];
        let mut deferred = Vec::new();
        for (i, a) in ordered.iter().enumerate() {
            let a = a.unwrap();
            let pty = self.p.types.subst(def.params[i].ty, subst);
            let unresolved = self.p.types.has_params(pty) && vars.iter().any(|v| !subst.contains_key(v));
            if unresolved {
                let v = self.check_expr(&a.value, None);
                if !self.p.types.is_literal(v.ty) {
                    let at = self.p.strip_ref(v.ty);
                    let target = self.p.strip_ref(pty);
                    if !match_type(&self.p.types, target, at, vars, subst) {
                        // Try viewing as a span (List -> span[T]) before giving up.
                        if let TyKind::Span(_) = self.p.types.kind(target) {
                            if let TyKind::Array(elem, _) = self.p.types.kind(at).clone() {
                                let sp = self.p.types.span(elem);
                                match_type(&self.p.types, target, sp, vars, subst);
                            } else if let Some(view) = self.view_as_span(v.clone(), a.value.span) {
                                match_type(&self.p.types, target, view.ty, vars, subst);
                            }
                        }
                    }
                }
                deferred.push(i);
                checked[i] = Some(v);
            } else {
                let v = self.check_expr(&a.value, Some(pty));
                checked[i] = Some(self.pass_arg(v, pty, def.params[i].mode, a.value.span));
            }
        }
        // Literals bind remaining generics to their default types.
        for &i in &deferred {
            let v = checked[i].as_ref().unwrap();
            if self.p.types.is_literal(v.ty) {
                let lit = if v.ty == FLOAT_LIT {
                    F64
                } else if v.ty == INT_LIT {
                    I32
                } else {
                    continue;
                };
                let pty = self.p.types.subst(def.params[i].ty, subst);
                match_type(&self.p.types, pty, lit, vars, subst);
            }
        }
        for &i in &deferred {
            let v = checked[i].take().unwrap();
            let pty = self.p.types.subst(def.params[i].ty, subst);
            let s = v.span;
            checked[i] = Some(self.pass_arg(v, pty, def.params[i].mode, s));
        }
        Some(checked.into_iter().map(|x| x.unwrap()).collect())
    }

    fn pass_arg(&mut self, v: Expr, pty: TyId, mode: ParamMode, span: Span) -> Expr {
        let v = self.coerce(v, pty, span);
        match mode {
            ParamMode::Own => self.consume(v),
            ParamMode::Mut => {
                if v.ty != ERROR {
                    if !is_place(&v) && !self.p.is_view(v.ty) {
                        self.err("V0306", span, "a `mut` parameter needs a variable, field or element", "temporary value")
                            .help("store the value in a variable first");
                    } else {
                        self.require_mutable(&v, span, "pass as `mut`");
                    }
                }
                v
            }
            ParamMode::Borrow => v,
        }
    }

    fn check_exclusive_args(&mut self, def: &FuncDef, all: &[Expr], span: Span) {
        let has_recv = all.len() == def.params.len() + 1;
        let modes: Vec<ParamMode> = if has_recv {
            std::iter::once(def.receiver.unwrap_or(ParamMode::Borrow)).chain(def.params.iter().map(|p| p.mode)).collect()
        } else {
            def.params.iter().map(|p| p.mode).collect()
        };
        let roots: Vec<Option<LocalId>> = all.iter().map(place_root).collect();
        for (i, m) in modes.iter().enumerate() {
            if *m != ParamMode::Mut {
                continue;
            }
            let Some(r) = roots[i] else { continue };
            for (j, other) in roots.iter().enumerate() {
                if i != j && *other == Some(r) && (modes[j] == ParamMode::Mut || !(self.p.types.is_numeric(all[j].ty) || all[j].ty == BOOL)) {
                    let name = self.local(r).name.clone();
                    let file = self.file();
                    self.err("V0307", all[j].span, format!("`{name}` is passed as `mut` and also used in another argument"), "overlapping access")
                        .also(file, all[i].span, "mutable borrow here")
                        .help("a value borrowed mutably must not be accessed any other way during the call");
                    let _ = span;
                    return;
                }
            }
        }
    }
}

/// The local a place expression is rooted at.
pub fn place_root(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        ExprKind::Local(l) | ExprKind::Move(l) => Some(*l),
        ExprKind::Field(b, _)
        | ExprKind::Component(b, _)
        | ExprKind::Index(b, _)
        | ExprKind::StrIndex(b, _)
        | ExprKind::Deref(b)
        | ExprKind::RefOf(b)
        | ExprKind::ArrayToSpan(b)
        | ExprKind::VariantField(b, _, _) => place_root(b),
        ExprKind::Slice { base, .. } => place_root(base),
        ExprKind::Call { args, .. } if !args.is_empty() => {
            // A projection through a method (`list.as_span()`) is rooted at its receiver.
            if matches!(e.ty, _) { place_root(&args[0]) } else { None }
        }
        _ => None,
    }
}
