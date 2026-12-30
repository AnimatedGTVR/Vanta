//! Expression checking and implicit conversions.

use super::*;
use crate::syntax::ast::{BinOp, ExprKind as E, UnOp};

impl<'p> Checker<'p> {
    /// Calling a null function value crashes, so creating one is an unsafe
    /// operation (it exists for C callbacks). Raw pointers are unsafe to use,
    /// so a null pointer is allowed anywhere.
    fn check_null_func(&mut self, t: TyId, span: Span) {
        if matches!(self.p.types.kind(t), TyKind::Func(..)) && self.f.as_ref().is_some_and(|f| f.unsafe_depth == 0) {
            self.err("V0803", span, "a null function value requires `unsafe`", "unsafe operation")
                .help("assign a real function; null function values exist for C callbacks and belong in `unsafe` code");
        }
    }

    pub fn mk(&self, kind: ExprKind, ty: TyId, span: Span) -> Expr {
        Expr { kind, ty, span }
    }

    pub fn error_expr(&self, span: Span) -> Expr {
        Expr { kind: ExprKind::Void, ty: ERROR, span }
    }

    pub fn check_expr(&mut self, e: &ast::Expr, expected: Option<TyId>) -> Expr {
        let span = e.span;
        match &e.kind {
            E::Int(v) => {
                let v = *v as i128;
                match expected.map(|t| self.p.types.kind(t).clone()) {
                    // Out-of-range literals stay untyped so `coerce` reports them.
                    Some(TyKind::Int(it)) if v >= it.min() && v <= it.max() => {
                        let ty = self.p.types.int(it);
                        self.mk(ExprKind::Int(v), ty, span)
                    }
                    Some(TyKind::Float(_)) => self.mk(ExprKind::Float(v as f64), expected.unwrap(), span),
                    _ => self.mk(ExprKind::Int(v), INT_LIT, span),
                }
            }
            E::Float(v) => match expected.map(|t| self.p.types.kind(t).clone()) {
                Some(TyKind::Float(_)) => self.mk(ExprKind::Float(*v), expected.unwrap(), span),
                _ => self.mk(ExprKind::Float(*v), FLOAT_LIT, span),
            },
            E::Str(s) => self.mk(ExprKind::Str(s.clone().into_bytes()), STR, span),
            E::Char(c) => self.mk(ExprKind::Char(*c), CHAR, span),
            E::Bool(b) => self.mk(ExprKind::Bool(*b), BOOL, span),
            E::None => match expected {
                Some(t) if matches!(self.p.types.kind(t), TyKind::Optional(_)) => self.mk(ExprKind::None, t, span),
                _ => self.mk(ExprKind::None, NONE_LIT, span),
            },
            E::Null => match expected {
                Some(t) if matches!(self.p.types.kind(t), TyKind::Ptr(_) | TyKind::Func(..)) => {
                    self.check_null_func(t, span);
                    self.mk(ExprKind::Null, t, span)
                }
                _ => self.mk(ExprKind::Null, NULL_LIT, span),
            },
            E::SelfValue => match self.f.as_ref().and_then(|f| f.self_local) {
                Some(l) => {
                    let ty = self.local(l).ty;
                    self.mk(ExprKind::Local(l), ty, span)
                }
                None => {
                    self.err("V0513", span, "`self` is only available inside methods", "no `self` here");
                    self.error_expr(span)
                }
            },
            E::Ident(name) => self.check_ident(name, span),
            E::Field(base, name) => self.check_field(base, name, span),
            E::Index(base, args) => self.check_index(base, args, span, expected),
            E::Call(callee, args) => self.check_call(callee, args, span, expected),
            E::Unary(op, inner) => self.check_unary(*op, inner, span, expected),
            E::Binary(op, a, b) => self.check_binary(*op, a, b, span, expected),
            E::Cast(inner, ty) => self.check_cast(inner, ty, span),
            E::Is(inner, pat) => {
                let scrut = self.check_expr(inner, None);
                let scrut = self.default_literal(scrut);
                let pat = self.check_pattern(pat, scrut.ty, true);
                self.bind_pattern_views(&pat, &scrut, span);
                self.mk(ExprKind::Is(Box::new(scrut), Box::new(pat)), BOOL, span)
            }
            E::Array(items) => self.check_array(items, span, expected),
            E::ArrayRepeat(value, count) => {
                let elem_expected = match expected.map(|t| self.p.types.kind(t).clone()) {
                    Some(TyKind::Array(el, _)) => Some(el),
                    _ => None,
                };
                let v = self.check_expr(value, elem_expected);
                let v = match elem_expected {
                    Some(t) => self.coerce(v, t, value.span),
                    None => self.default_literal(v),
                };
                let scope = self.fsr().type_scope.clone();
                let n = Collector::new(self.p, self.diags).const_int(count, &scope);
                let Some(n) = n.filter(|n| *n >= 0) else {
                    return self.error_expr(span);
                };
                if self.p.needs_drop(v.ty) {
                    let tn = self.ty_name(v.ty);
                    self.err("V0303", value.span, format!("`[value; count]` copies its value, but `{tn}` cannot be copied"), "owns a resource");
                }
                let ty = self.p.types.array(v.ty, n as u64);
                self.mk(ExprKind::ArrayRepeat(Box::new(v), n as u64), ty, span)
            }
            E::Range { .. } => {
                self.err("V0213", span, "a range is only valid in `each`, slicing and patterns", "range here")
                    .help("iterate with `each i in 0..n [ ... ]` or slice with `xs[a..b]`");
                self.error_expr(span)
            }
            E::Ref(inner) => {
                let place = self.check_expr(inner, None);
                if !is_place(&place) {
                    self.err("V0304", inner.span, "`ref` needs a place (a variable, field or element)", "not a place");
                    return self.error_expr(span);
                }
                let inner_ty = self.p.strip_ref(place.ty);
                let ty = self.p.types.reference(inner_ty);
                let place = self.auto_deref(place);
                self.mk(ExprKind::RefOf(Box::new(place)), ty, span)
            }
            E::Try(inner) => self.check_try(inner, span),
            E::Match(scrut, arms) => self.check_match(scrut, arms, span, expected, false),
            E::Spawn(inner) => self.check_spawn(inner, span),
            E::Await(items) => self.check_await(items, span),
            E::OptionalType(_) | E::TypeExpr(_) => {
                self.err("V0509", span, "a type is not a value", "type in value position");
                self.error_expr(span)
            }
        }
    }

    fn check_ident(&mut self, name: &str, span: Span) -> Expr {
        match self.lookup_value(name) {
            Some(ValueRes::Local(l)) => {
                self.mark_used(l);
                self.check_parallel_capture(l, span, false);
                let local = self.local(l);
                let ty = local.ty;
                if local.is_ref {
                    let inner = self.p.strip_ref(ty);
                    let r = self.mk(ExprKind::Local(l), ty, span);
                    return self.mk(ExprKind::Deref(Box::new(r)), inner, span);
                }
                self.mk(ExprKind::Local(l), ty, span)
            }
            Some(ValueRes::SelfField(i)) => {
                let self_l = self.fsr().self_local.unwrap();
                self.mark_used(self_l);
                let self_ty = self.local(self_l).ty;
                let base = self.mk(ExprKind::Local(self_l), self_ty, span);
                self.field_expr(base, i, span)
            }
            Some(ValueRes::SelfComponentField(ci, fi)) => {
                let self_l = self.fsr().self_local.unwrap();
                let self_ty = self.local(self_l).ty;
                let base = self.mk(ExprKind::Local(self_l), self_ty, span);
                let comp = self.component_expr(base, ci, span);
                self.field_expr(comp, fi, span)
            }
            Some(ValueRes::ConstParam(p)) => {
                let ty = self.p.params[p.0 as usize].const_ty.unwrap_or(USIZE);
                self.mk(ExprKind::ConstParam(p), ty, span)
            }
            Some(ValueRes::Symbol(Symbol::Global(g))) => self.global_expr(g, span),
            Some(ValueRes::Symbol(Symbol::Func(f))) => {
                let def = &self.p.funcs[f.0 as usize];
                if !def.generics.is_empty() {
                    self.err("V0214", span, format!("generic function `{name}` needs explicit type arguments to be used as a value"), "generic function");
                    return self.error_expr(span);
                }
                let ps = def.params.iter().map(|p| p.ty).collect();
                let ret = def.ret;
                let ty = self.p.types.intern(TyKind::Func(ps, ret));
                self.mk(ExprKind::Func(f, Vec::new()), ty, span)
            }
            Some(ValueRes::Symbol(s)) => {
                let what = match s {
                    Symbol::Module(_) => "a module",
                    Symbol::Adt(_) | Symbol::Alias(_) => "a type",
                    Symbol::Iface(_) => "an interface",
                    _ => "not a value",
                };
                self.err("V0515", span, format!("`{name}` is {what}, not a value"), "not a value")
                    .help("call a function or construct a value, e.g. `io.print(...)` or `Point(x: 1, y: 2)`");
                self.error_expr(span)
            }
            None => {
                let mut candidates: Vec<String> = self.fsr().scopes.iter().flat_map(|s| s.names.keys().cloned()).collect();
                let module = self.module();
                candidates.extend(Collector::new(self.p, self.diags).names_in_scope(module));
                if let Some(owner) = self.fsr().owner {
                    candidates.extend(self.p.adts[owner.0 as usize].fields.iter().map(|f| f.name.clone()));
                }
                let hint = crate::diag::suggest(name, candidates.iter().map(|s| s.as_str())).map(|s| s.to_string());
                let d = self.err("V0516", span, format!("cannot find `{name}` in this scope"), "not found");
                if let Some(h) = hint {
                    d.help.push(format!("did you mean `{h}`?"));
                } else if ["print", "println", "printf"].contains(&name) {
                    d.help.push("printing lives in the standard library: `use std.io` and call `io.print(...)`".into());
                }
                self.error_expr(span)
            }
        }
    }

    pub fn global_expr(&mut self, g: GlobalId, span: Span) -> Expr {
        let def = self.p.globals[g.0 as usize].clone();
        if def.mutable {
            if self.fsr().unsafe_depth == 0 {
                self.err("V0802", span, format!("access to global variable `{}` requires `unsafe`", def.name), "mutable global")
                    .help("wrap the access in `unsafe [ ... ]`; mutable globals are shared state the compiler cannot check");
            }
            self.fs().effects.impure = true;
        }
        if def.ty == ERROR && def.value.is_none() {
            // A constant used before its initializer was checked: `check_globals`
            // checks this expression again once the type is known.
            self.unknown_global = Some(g);
            return self.error_expr(span);
        }
        self.mk(ExprKind::Global(g), def.ty, span)
    }

    /// Reads through references automatically (`r.field` for `r: ref[T]`).
    pub fn auto_deref(&mut self, mut e: Expr) -> Expr {
        while let TyKind::Ref(inner) = self.p.types.kind(e.ty).clone() {
            let span = e.span;
            e = self.mk(ExprKind::Deref(Box::new(e)), inner, span);
        }
        e
    }

    pub fn field_expr(&mut self, base: Expr, index: u32, span: Span) -> Expr {
        let base = self.auto_deref(base);
        let Some((adt, subst)) = self.p.adt_subst(base.ty) else { return self.error_expr(span) };
        let fty = self.p.adts[adt.0 as usize].fields[index as usize].ty;
        let fty = self.p.types.subst(fty, &subst);
        self.mk(ExprKind::Field(Box::new(base), index), fty, span)
    }

    pub fn component_expr(&mut self, base: Expr, index: u32, span: Span) -> Expr {
        let base = self.auto_deref(base);
        let Some((adt, subst)) = self.p.adt_subst(base.ty) else { return self.error_expr(span) };
        let cty = self.p.adts[adt.0 as usize].components[index as usize];
        let cty = self.p.types.subst(cty, &subst);
        self.mk(ExprKind::Component(Box::new(base), index), cty, span)
    }

    /// Whether code in the current function may see a member with these flags.
    pub fn member_visible(&self, adt: AdtId, public: bool, private: bool) -> bool {
        let def = &self.p.adts[adt.0 as usize];
        let current_owner = self.f.as_ref().and_then(|f| f.self_ty).and_then(|t| match self.p.types.kind(t) {
            TyKind::Adt(a, _) => Some(*a),
            _ => None,
        });
        if private {
            return current_owner == Some(adt) || self.f.as_ref().is_some_and(|f| f.owner == Some(adt));
        }
        if public {
            return true;
        }
        let here = self.module();
        self.p.modules[def.module.0 as usize].package == self.p.modules[here.0 as usize].package
    }

    /// Finds a field by name in a struct and its components (shallowest wins).
    /// Returns the component path and field index.
    pub fn find_field(&self, adt: AdtId, name: &str) -> Result<Option<(Vec<u32>, u32)>, (String, String)> {
        let def = &self.p.adts[adt.0 as usize];
        if let Some(i) = def.fields.iter().position(|f| f.name == name) {
            return Ok(Some((Vec::new(), i as u32)));
        }
        let mut found: Vec<(Vec<u32>, u32, String)> = Vec::new();
        for (ci, c) in def.components.iter().enumerate() {
            if let TyKind::Adt(ca, _) = self.p.types.kind(*c) {
                if let Ok(Some((mut path, fi))) = self.find_field(*ca, name) {
                    path.insert(0, ci as u32);
                    found.push((path, fi, self.p.adts[ca.0 as usize].name.clone()));
                }
            }
        }
        if found.is_empty() {
            return Ok(None);
        }
        let min = found.iter().map(|f| f.0.len()).min().unwrap();
        let shallow: Vec<_> = found.into_iter().filter(|f| f.0.len() == min).collect();
        if shallow.len() > 1 {
            return Err((shallow[0].2.clone(), shallow[1].2.clone()));
        }
        let (path, fi, _) = shallow.into_iter().next().unwrap();
        Ok(Some((path, fi)))
    }

    fn check_field(&mut self, base: &ast::Expr, name: &ast::Ident, span: Span) -> Expr {
        // Paths: module members, enum variants, static constants.
        if let Some(res) = self.try_path(base) {
            match res {
                PathRes::Module(m) => {
                    let here = self.module();
                    let member = Collector::new(self.p, self.diags).module_member(m, &name.name, here);
                    return match member {
                        Some(Ok(Symbol::Global(g))) => self.global_expr(g, span),
                        Some(Ok(Symbol::Func(f))) => {
                            let def = &self.p.funcs[f.0 as usize];
                            let ps = def.params.iter().map(|p| p.ty).collect();
                            let ret = def.ret;
                            let ty = self.p.types.intern(TyKind::Func(ps, ret));
                            self.mk(ExprKind::Func(f, Vec::new()), ty, span)
                        }
                        Some(Ok(_)) => {
                            self.err("V0515", span, format!("`{}` is a type or module, not a value", name.name), "not a value");
                            self.error_expr(span)
                        }
                        Some(Err(_)) => {
                            self.err("V0506", name.span, format!("`{}` is not public", name.name), "not visible here");
                            self.error_expr(span)
                        }
                        None => {
                            let mname = self.p.modules[m.0 as usize].name.clone();
                            let candidates: Vec<String> = self.p.modules[m.0 as usize].items.keys().cloned().collect();
                            let hint = crate::diag::suggest(&name.name, candidates.iter().map(|s| s.as_str())).map(|s| s.to_string());
                            let d = self.err("V0507", name.span, format!("module `{mname}` has no item `{}`", name.name), "not found");
                            if let Some(h) = hint {
                                d.help.push(format!("did you mean `{h}`?"));
                            }
                            self.error_expr(span)
                        }
                    };
                }
                PathRes::Type(ty) => {
                    if let Some((adt, _)) = self.p.adt_subst(ty) {
                        let def = self.p.adts[adt.0 as usize].clone();
                        if let Some(vi) = def.variants.iter().position(|v| v.name == name.name) {
                            if !def.variants[vi].fields.is_empty() {
                                self.err("V0215", span, format!("variant `{}` has fields; construct it with arguments", name.name), "missing arguments");
                                return self.error_expr(span);
                            }
                            let gargs = match self.p.types.kind(ty) {
                                TyKind::Adt(_, a) => a.clone(),
                                _ => Vec::new(),
                            };
                            return self.mk(ExprKind::Variant { adt, gargs, variant: vi as u32, fields: Vec::new() }, ty, span);
                        }
                        let tn = def.name.clone();
                        let d = self.err("V0517", name.span, format!("type `{tn}` has no variant or constant `{}`", name.name), "not found");
                        if def.methods.contains_key(&name.name) {
                            d.help.push(format!("`{}` is a function; call it: `{tn}.{}(...)`", name.name, name.name));
                        }
                        return self.error_expr(span);
                    }
                    self.err("V0517", span, "this type has no members", "not found");
                    return self.error_expr(span);
                }
            }
        }
        let b = self.check_expr(base, None);
        if b.ty == ERROR {
            return self.error_expr(span);
        }
        self.value_field(b, name, span)
    }

    pub fn value_field(&mut self, b: Expr, name: &ast::Ident, span: Span) -> Expr {
        let mut b = self.auto_deref(b);
        if let TyKind::Ptr(inner) = self.p.types.kind(b.ty).clone() {
            if self.fsr().unsafe_depth == 0 {
                self.err("V0803", span, "reading through a raw pointer requires `unsafe`", "raw pointer").help("wrap the access in `unsafe [ ... ]`");
            }
            let bspan = b.span;
            b = self.mk(ExprKind::Deref(Box::new(b)), inner, bspan);
        }
        let Some((adt, _)) = self.p.adt_subst(b.ty) else {
            let tn = self.ty_name(b.ty);
            let d = self.err("V0518", name.span, format!("`{tn}` has no field `{}`", name.name), "unknown field");
            if ["len", "is_some", "is_none", "unwrap", "bytes"].contains(&name.name.as_str()) {
                d.help.push(format!("`{}` is a method: write `.{}()`", name.name, name.name));
            }
            return self.error_expr(span);
        };
        let def = self.p.adts[adt.0 as usize].clone();
        // Component by name: `entity.Transform`.
        if let Some(ci) =
            def.components.iter().position(|c| matches!(self.p.types.kind(*c), TyKind::Adt(ca, _) if self.p.adts[ca.0 as usize].name == name.name))
        {
            return self.component_expr(b, ci as u32, span);
        }
        match self.find_field(adt, &name.name) {
            Ok(Some((path, fi))) => {
                let mut cur = b;
                for ci in &path {
                    cur = self.component_expr(cur, *ci, span);
                }
                let (target_adt, _) = self.p.adt_subst(cur.ty).unwrap();
                let fd = self.p.adts[target_adt.0 as usize].fields[fi as usize].clone();
                if !self.member_visible(target_adt, fd.public, fd.private) {
                    let tn = self.p.adts[target_adt.0 as usize].name.clone();
                    self.err("V0506", name.span, format!("field `{}` of `{tn}` is private", name.name), "not visible here");
                }
                return self.field_expr(cur, fi, span);
            }
            Ok(None) => {}
            Err((a, bname)) => {
                self.err("V0519", name.span, format!("field `{}` is ambiguous: it exists in both `{a}` and `{bname}`", name.name), "ambiguous")
                    .help(format!("name the component: `value.{a}.{}`", name.name));
                return self.error_expr(span);
            }
        }
        if let Some(prop) = def.properties.iter().find(|p| p.name == name.name).cloned() {
            let Some(getter) = prop.getter else {
                self.err("V0520", name.span, format!("property `{}` has no getter", name.name), "write-only property");
                return self.error_expr(span);
            };
            let gargs = match self.p.types.kind(b.ty) {
                TyKind::Adt(_, a) => a.clone(),
                _ => Vec::new(),
            };
            let subst: HashMap<ParamId, GArg> = def.generics.iter().copied().zip(gargs.iter().copied()).collect();
            let ty = self.p.types.subst(prop.ty, &subst);
            return self.mk(ExprKind::Call { func: getter, gargs, args: vec![b] }, ty, span);
        }
        if def.variants.iter().any(|v| v.name == name.name) {
            self.err(
                "V0518",
                name.span,
                format!("`{}` is a variant; use `{}.{}` on the type or `match` on the value", name.name, def.name, name.name),
                "variant",
            );
            return self.error_expr(span);
        }
        let candidates: Vec<String> = def.fields.iter().map(|f| f.name.clone()).chain(def.properties.iter().map(|p| p.name.clone())).collect();
        let hint = crate::diag::suggest(&name.name, candidates.iter().map(|s| s.as_str())).map(|s| s.to_string());
        let tn = self.ty_name(b.ty);
        let d = self.err("V0518", name.span, format!("`{tn}` has no field `{}`", name.name), "unknown field");
        if let Some(h) = hint {
            d.help.push(format!("did you mean `{h}`?"));
        } else if def.methods.contains_key(&name.name) {
            d.help.push(format!("`{}` is a method: call it with `.{}()`", name.name, name.name));
        }
        self.error_expr(span)
    }

    /// Interprets an expression as a path to a module or type, if it is one.
    pub fn try_path(&mut self, e: &ast::Expr) -> Option<PathRes> {
        match &e.kind {
            E::Ident(name) => {
                if self.find_local(name).is_some() {
                    return None;
                }
                if let Some(f) = &self.f {
                    if f.owner.is_some_and(|o| self.p.adts[o.0 as usize].fields.iter().any(|fd| &fd.name == name)) {
                        return None;
                    }
                    if let Some(p) = f.type_scope.generics.get(name) {
                        if self.p.params[p.0 as usize].const_ty.is_none() {
                            let t = self.p.types.intern(TyKind::Param(*p));
                            return Some(PathRes::Type(t));
                        }
                        return None;
                    }
                }
                if name == "Self" {
                    return self.f.as_ref().and_then(|f| f.self_ty).map(PathRes::Type);
                }
                let module = self.module();
                match Collector::new(self.p, self.diags).lookup(module, name) {
                    Some(Symbol::Module(m)) => Some(PathRes::Module(m)),
                    Some(Symbol::Adt(a)) => {
                        let def = &self.p.adts[a.0 as usize];
                        if def.generics.is_empty() {
                            Some(PathRes::Type(self.p.types.intern(TyKind::Adt(a, Vec::new()))))
                        } else if let Some(st) =
                            self.f.as_ref().and_then(|f| f.self_ty).filter(|st| matches!(self.p.types.kind(*st), TyKind::Adt(sa, _) if *sa == a))
                        {
                            Some(PathRes::Type(st))
                        } else {
                            // Generic type without arguments: arguments are inferred at construction.
                            let args = def.generics.iter().map(|g| GArg::Ty(TyId(u32::MAX - g.0))).collect::<Vec<_>>();
                            let _ = args;
                            Some(PathRes::Type(self.p.types.intern(TyKind::Adt(a, Vec::new()))))
                        }
                    }
                    Some(Symbol::Alias(id)) => {
                        let t = Collector::new(self.p, self.diags).alias_type(id)?;
                        Some(PathRes::Type(t))
                    }
                    _ => None,
                }
            }
            E::Field(base, name) => match self.try_path(base)? {
                PathRes::Module(m) => {
                    let here = self.module();
                    match Collector::new(self.p, self.diags).module_member(m, &name.name, here) {
                        Some(Ok(Symbol::Module(sub))) => Some(PathRes::Module(sub)),
                        Some(Ok(Symbol::Adt(a))) => Some(PathRes::Type(self.p.types.intern(TyKind::Adt(a, Vec::new())))),
                        Some(Ok(Symbol::Alias(id))) => Collector::new(self.p, self.diags).alias_type(id).map(PathRes::Type),
                        _ => None,
                    }
                }
                PathRes::Type(_) => None,
            },
            E::Index(base, _) => {
                // `Vector[f32, 3]` as a type path.
                let res = self.try_path(base)?;
                if let PathRes::Type(_) = res {
                    let texpr = super::super::collect::expr_to_type_expr(e)?;
                    let t = self.resolve_type(&texpr);
                    return Some(PathRes::Type(t));
                }
                None
            }
            _ => None,
        }
    }

    fn check_index(&mut self, base: &ast::Expr, args: &[ast::Expr], span: Span, _expected: Option<TyId>) -> Expr {
        if let E::Ident(name) = &base.kind {
            if (name == "sizeof" || name == "alignof") && self.find_local(name).is_none() {
                if args.len() != 1 {
                    self.err("V0216", span, format!("`{name}` takes one type: `{name}[T]`"), "wrong arguments");
                    return self.error_expr(span);
                }
                let Some(texpr) = super::super::collect::expr_to_type_expr(&args[0]) else {
                    self.err("V0509", args[0].span, "expected a type", "not a type");
                    return self.error_expr(span);
                };
                let ty = self.resolve_type(&texpr);
                let b = if name == "sizeof" { Builtin::SizeOf(ty) } else { Builtin::AlignOf(ty) };
                return self.mk(ExprKind::Builtin(b, Vec::new()), USIZE, span);
            }
        }
        if self.try_path(base).is_some() {
            self.err("V0515", span, "a type is not a value", "type used as a value").help("construct a value with `Type(...)`");
            return self.error_expr(span);
        }
        let b = self.check_expr(base, None);
        if b.ty == ERROR {
            return self.error_expr(span);
        }
        if args.len() != 1 {
            self.err("V0216", span, "indexing takes exactly one index", "wrong number of indices");
            return self.error_expr(span);
        }
        self.index_value(b, &args[0], span)
    }

    pub fn index_value(&mut self, b: Expr, arg: &ast::Expr, span: Span) -> Expr {
        let b = self.auto_deref(b);
        if let E::Range { lo, hi, inclusive } = &arg.kind {
            let lo = lo.as_ref().map(|e| {
                let x = self.check_expr(e, Some(USIZE));
                Box::new(self.coerce_index(x, e.span))
            });
            let hi = hi.as_ref().map(|e| {
                let x = self.check_expr(e, Some(USIZE));
                Box::new(self.coerce_index(x, e.span))
            });
            let ty = match self.p.types.kind(b.ty).clone() {
                TyKind::Array(el, _) | TyKind::Span(el) => self.p.types.span(el),
                TyKind::Str => STR,
                _ => {
                    // Types viewable as spans (Buffer, List).
                    if let Some(view) = self.view_as_span(b.clone(), span) {
                        let el = match self.p.types.kind(view.ty) {
                            TyKind::Span(el) => *el,
                            _ => unreachable!(),
                        };
                        let ty = self.p.types.span(el);
                        return self.mk(ExprKind::Slice { base: Box::new(view), lo, hi, inclusive: *inclusive }, ty, span);
                    }
                    let tn = self.ty_name(b.ty);
                    self.err("V0217", span, format!("`{tn}` cannot be sliced"), "not sliceable");
                    return self.error_expr(span);
                }
            };
            return self.mk(ExprKind::Slice { base: Box::new(b), lo, hi, inclusive: *inclusive }, ty, span);
        }
        let idx = self.check_expr(arg, Some(USIZE));
        let idx = self.coerce_index(idx, arg.span);
        match self.p.types.kind(b.ty).clone() {
            TyKind::Array(el, _) | TyKind::Span(el) => self.mk(ExprKind::Index(Box::new(b), Box::new(idx)), el, span),
            TyKind::Str => self.mk(ExprKind::StrIndex(Box::new(b), Box::new(idx)), U8, span),
            TyKind::Ptr(el) => {
                if self.fsr().unsafe_depth == 0 {
                    self.err("V0803", span, "indexing a raw pointer requires `unsafe`", "raw pointer")
                        .help("pointer indexing is not bounds-checked; wrap it in `unsafe [ ... ]` or use a span");
                }
                self.mk(ExprKind::PtrIndex(Box::new(b), Box::new(idx)), el, span)
            }
            TyKind::Adt(..) => {
                if let Some(iface) = self.p.lang.index {
                    if let Some((imp, _)) = super::super::collect::find_impl(self.p, iface, b.ty) {
                        let func = self.p.impls[imp.0 as usize].methods.get("index").copied();
                        if let Some(func) = func {
                            let gargs = self.p.method_gargs(func, b.ty);
                            let ret = self.call_ret_type(func, &gargs, &[]);
                            let call = self.mk(ExprKind::Call { func, gargs, args: vec![b, idx] }, ret, span);
                            return self.auto_deref(call);
                        }
                    }
                }
                let tn = self.ty_name(b.ty);
                self.err("V0217", span, format!("`{tn}` cannot be indexed"), "not indexable").help(format!("implement `Index` for `{tn}`"));
                self.error_expr(span)
            }
            TyKind::Param(p) => {
                let pn = self.p.params[p.0 as usize].name.clone();
                self.err("V0217", span, format!("values of generic type `{pn}` cannot be indexed"), "not indexable");
                self.error_expr(span)
            }
            _ => {
                let tn = self.ty_name(b.ty);
                self.err("V0217", span, format!("`{tn}` cannot be indexed"), "not indexable");
                self.error_expr(span)
            }
        }
    }

    /// Indices may be any integer type; they are converted to `usize` (negative values panic).
    pub fn coerce_index(&mut self, e: Expr, span: Span) -> Expr {
        if e.ty == ERROR {
            return e;
        }
        if e.ty == INT_LIT {
            return self.coerce(e, USIZE, span);
        }
        if self.p.types.as_int(e.ty).is_some() {
            if e.ty == USIZE {
                return e;
            }
            return self.mk(ExprKind::Cast(Box::new(e), CastKind::Int), USIZE, span);
        }
        let tn = self.ty_name(e.ty);
        self.err("V0204", span, format!("index must be an integer, found `{tn}`"), "not an integer");
        self.error_expr(span)
    }

    fn check_unary(&mut self, op: UnOp, inner: &ast::Expr, span: Span, expected: Option<TyId>) -> Expr {
        match op {
            UnOp::Neg => {
                if let E::Int(v) = &inner.kind {
                    let v = -(*v as i128);
                    return match expected.map(|t| self.p.types.kind(t).clone()) {
                        Some(TyKind::Int(it)) => {
                            let ty = self.p.types.int(it);
                            self.mk(ExprKind::Int(v), ty, span)
                        }
                        Some(TyKind::Float(_)) => self.mk(ExprKind::Float(v as f64), expected.unwrap(), span),
                        _ => self.mk(ExprKind::Int(v), INT_LIT, span),
                    };
                }
                if let E::Float(v) = &inner.kind {
                    let ty = match expected {
                        Some(t) if self.p.types.is_float(t) => t,
                        _ => FLOAT_LIT,
                    };
                    return self.mk(ExprKind::Float(-v), ty, span);
                }
                let e = self.check_expr(inner, expected);
                if e.ty == ERROR {
                    return e;
                }
                let ok = match self.p.types.kind(e.ty).clone() {
                    TyKind::Int(i) => i.signed(),
                    TyKind::Float(_) | TyKind::IntLit | TyKind::FloatLit => true,
                    TyKind::Param(p) => self.param_has(p, &[self.p.lang.numeric, self.p.lang.float]),
                    _ => false,
                };
                if !ok {
                    let tn = self.ty_name(e.ty);
                    self.err("V0218", span, format!("cannot negate a value of type `{tn}`"), "negation needs a signed number");
                    return self.error_expr(span);
                }
                let ty = e.ty;
                self.mk(ExprKind::Unary(op, Box::new(e)), ty, span)
            }
            UnOp::Not => {
                let e = self.check_expr(inner, Some(BOOL));
                let e = self.coerce(e, BOOL, inner.span);
                self.mk(ExprKind::Unary(op, Box::new(e)), BOOL, span)
            }
            UnOp::BitNot => {
                let e = self.check_expr(inner, expected);
                let e = self.default_literal(e);
                let ok = matches!(self.p.types.kind(e.ty), TyKind::Int(_))
                    || matches!(self.p.types.kind(e.ty), TyKind::Param(p) if self.param_has(*p, &[self.p.lang.integer]));
                if !ok && e.ty != ERROR {
                    let tn = self.ty_name(e.ty);
                    self.err("V0218", span, format!("`~` needs an integer, found `{tn}`"), "not an integer");
                    return self.error_expr(span);
                }
                let ty = e.ty;
                self.mk(ExprKind::Unary(op, Box::new(e)), ty, span)
            }
        }
    }

    pub fn param_has(&self, p: ParamId, ifaces: &[Option<IfaceId>]) -> bool {
        let bounds = &self.p.params[p.0 as usize].bounds;
        ifaces.iter().flatten().any(|i| bounds.contains(i))
    }

    fn check_binary(&mut self, op: BinOp, a: &ast::Expr, b: &ast::Expr, span: Span, expected: Option<TyId>) -> Expr {
        match op {
            BinOp::And | BinOp::Or => {
                let l = self.check_expr(a, Some(BOOL));
                let l = self.coerce(l, BOOL, a.span);
                let r = self.check_expr(b, Some(BOOL));
                let r = self.coerce(r, BOOL, b.span);
                return self.mk(ExprKind::Binary(op, Box::new(l), Box::new(r)), BOOL, span);
            }
            BinOp::Coalesce => {
                let l = self.check_expr(a, None);
                let TyKind::Optional(inner) = self.p.types.kind(l.ty).clone() else {
                    if l.ty != ERROR {
                        let tn = self.ty_name(l.ty);
                        self.err("V0219", a.span, format!("`??` needs an optional value on the left, found `{tn}`"), "not optional");
                    }
                    return self.error_expr(span);
                };
                let r = self.check_expr(b, Some(inner));
                let r = self.coerce(r, inner, b.span);
                return self.mk(ExprKind::Coalesce(Box::new(l), Box::new(r)), inner, span);
            }
            _ => {}
        }
        // `x == none` / `x != none` test an optional for absence (`x is none`).
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            let (value, other) = if matches!(b.kind, E::None) {
                (Some(a), b)
            } else if matches!(a.kind, E::None) {
                (Some(b), a)
            } else {
                (None, a)
            };
            if let Some(value) = value {
                let v = self.check_expr(value, None);
                if v.ty == ERROR {
                    return self.error_expr(span);
                }
                if !matches!(self.p.types.kind(self.p.strip_ref(v.ty)), TyKind::Optional(_)) {
                    let tn = self.ty_name(v.ty);
                    self.err("V0221", other.span, format!("only optional values can be compared with `none`; `{tn}` is not optional"), "not optional");
                    return self.error_expr(span);
                }
                let test = self.mk(ExprKind::Is(Box::new(v), Box::new(Pattern::None)), BOOL, span);
                return if op == BinOp::Eq { test } else { self.mk(ExprKind::Unary(UnOp::Not, Box::new(test)), BOOL, span) };
            }
        }
        let arith_expected = if op.is_comparison() { None } else { expected };
        let mut l = self.check_expr(a, arith_expected);
        let mut r = self.check_expr(b, if self.p.types.is_literal(l.ty) { arith_expected } else { Some(l.ty) });
        if l.ty == ERROR || r.ty == ERROR {
            return self.error_expr(span);
        }
        // String concatenation.
        let lstr = self.is_stringish(l.ty);
        let rstr = self.is_stringish(r.ty);
        if op == BinOp::Add && (lstr || rstr) {
            if !(lstr && rstr) {
                let (ln, rn) = (self.ty_name(l.ty), self.ty_name(r.ty));
                self.err("V0204", span, format!("cannot add `{ln}` and `{rn}`"), "mismatched operands")
                    .help("convert the value to a string first, e.g. `strings.from(value)`");
                return self.error_expr(span);
            }
            let Some(string) = self.p.lang.string else {
                self.err("V0220", span, "string concatenation needs the standard library `String` type", "no `String` available");
                return self.error_expr(span);
            };
            if self.p.target.freestanding {
                self.err("V0220", span, "string concatenation allocates and is unavailable in freestanding builds", "allocates");
            }
            self.fs().effects.allocates = true;
            let l = self.coerce_to_str(l);
            let r = self.coerce_to_str(r);
            let ty = self.p.types.intern(TyKind::Adt(string, Vec::new()));
            return self.mk(ExprKind::StrConcat(Box::new(l), Box::new(r)), ty, span);
        }
        // Optional comparison with `none`.
        if matches!(op, BinOp::Eq | BinOp::Ne) && (l.ty == NONE_LIT || r.ty == NONE_LIT) {
            let (val, _) = if l.ty == NONE_LIT { (r, l) } else { (l, r) };
            if !matches!(self.p.types.kind(val.ty), TyKind::Optional(_)) {
                let tn = self.ty_name(val.ty);
                self.err("V0204", span, format!("only optional values can be compared with `none`, found `{tn}`"), "not optional");
                return self.error_expr(span);
            }
            let b = if op == BinOp::Eq { Builtin::IsNone } else { Builtin::IsSome };
            return self.mk(ExprKind::Builtin(b, vec![val]), BOOL, span);
        }
        // Unify operand types: literals adopt the other side; integers widen.
        let ty = match self.unify_operands(&mut l, &mut r, op, span) {
            Some(t) => t,
            None => return self.error_expr(span),
        };
        let kind = self.p.types.kind(ty).clone();
        let lang = self.p.lang;
        let (numeric, integer, ord, eq) = match &kind {
            TyKind::Int(_) | TyKind::IntLit => (true, true, true, true),
            TyKind::Float(_) | TyKind::FloatLit => (true, false, true, true),
            TyKind::Char => (false, false, true, true),
            TyKind::Str => (false, false, true, true),
            TyKind::Bool => (false, false, false, true),
            TyKind::Ptr(_) => (false, false, false, true),
            TyKind::Adt(a, _) => (false, false, false, matches!(self.p.adts[a.0 as usize].kind, AdtKind::Enum { has_payload: false, .. })),
            TyKind::Param(p) => (
                self.param_has(*p, &[lang.numeric, lang.integer, lang.float]),
                self.param_has(*p, &[lang.integer]),
                self.param_has(*p, &[lang.ord, lang.numeric, lang.integer, lang.float]),
                self.param_has(*p, &[lang.eq, lang.ord, lang.numeric, lang.integer, lang.float]),
            ),
            _ => (false, false, false, false),
        };
        let tn = self.ty_name(ty);
        let (allowed, result) = match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => (numeric, ty),
            BinOp::Rem => (numeric, ty),
            BinOp::AddWrap | BinOp::SubWrap | BinOp::MulWrap => (integer, ty),
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => (integer || kind == TyKind::Bool, ty),
            BinOp::Shl | BinOp::Shr => (integer, ty),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => (ord, BOOL),
            BinOp::Eq | BinOp::Ne => (eq, BOOL),
            _ => (false, ty),
        };
        if !allowed {
            let d = self.err("V0221", span, format!("operator `{}` is not defined for `{tn}`", op.symbol()), "unsupported operator");
            if matches!(kind, TyKind::Param(_)) {
                let need = match op {
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => "Ord",
                    BinOp::Eq | BinOp::Ne => "Eq",
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr | BinOp::AddWrap | BinOp::SubWrap | BinOp::MulWrap => "Integer",
                    _ => "Numeric",
                };
                d.help.push(format!("add a bound: `{tn}: {need}`"));
            } else if matches!(kind, TyKind::Adt(..)) {
                d.help.push("operators on user types are not supported in v0.1; call a method instead".into());
            }
            return self.error_expr(span);
        }
        if op == BinOp::Rem && matches!(kind, TyKind::Float(_)) {
            // C has no float `%`; lowered to fmod by the backend.
        }
        // Constant-fold literal arithmetic so literals keep adapting to context.
        if let (ExprKind::Int(x), ExprKind::Int(y), TyKind::IntLit) = (&l.kind, &r.kind, &kind) {
            if let Some(v) = fold_int(op, *x, *y) {
                return match v {
                    Folded::Int(v) => self.mk(ExprKind::Int(v), INT_LIT, span),
                    Folded::Bool(b) => self.mk(ExprKind::Bool(b), BOOL, span),
                };
            }
            if matches!(op, BinOp::Div | BinOp::Rem) && *y == 0 {
                self.err("V0406", span, "division by zero in a constant expression", "divides by zero");
                return self.error_expr(span);
            }
        }
        if matches!(op, BinOp::Div | BinOp::Rem) && matches!(r.kind, ExprKind::Int(0)) && self.p.types.is_int(ty) {
            self.err("V0406", span, "division by zero", "divisor is zero");
        }
        self.mk(ExprKind::Binary(op, Box::new(l), Box::new(r)), result, span)
    }

    pub fn is_stringish(&self, ty: TyId) -> bool {
        ty == STR || self.p.lang.string.is_some_and(|s| matches!(self.p.types.kind(ty), TyKind::Adt(a, _) if *a == s))
    }

    /// Views a `String` as a `str`.
    pub fn coerce_to_str(&mut self, e: Expr) -> Expr {
        if e.ty == STR {
            return e;
        }
        let span = e.span;
        if let Some(iface) = self.p.lang.as_str {
            if let Some((imp, _)) = super::super::collect::find_impl(self.p, iface, e.ty) {
                if let Some(f) = self.p.impls[imp.0 as usize].methods.get("as_str").copied() {
                    let gargs = self.p.method_gargs(f, e.ty);
                    return self.mk(ExprKind::Call { func: f, gargs, args: vec![e] }, STR, span);
                }
            }
        }
        e
    }

    fn unify_operands(&mut self, l: &mut Expr, r: &mut Expr, op: BinOp, span: Span) -> Option<TyId> {
        let (lt, rt) = (l.ty, r.ty);
        if lt == rt {
            return Some(lt);
        }
        let shift = matches!(op, BinOp::Shl | BinOp::Shr);
        if shift {
            // The shift amount may be any integer type.
            if self.p.types.is_int(rt) {
                if rt == INT_LIT {
                    let target = if lt == INT_LIT { I32 } else { lt };
                    *r = self.coerce(r.clone(), if self.p.types.as_int(target).is_some() { U32 } else { target }, r.span);
                }
                if lt == INT_LIT {
                    *l = self.default_literal(l.clone());
                }
                return Some(l.ty);
            }
        }
        if self.p.types.is_literal(lt) && !self.p.types.is_literal(rt) {
            *l = self.coerce(l.clone(), rt, l.span);
            return if l.ty == ERROR { None } else { Some(rt) };
        }
        if self.p.types.is_literal(rt) && !self.p.types.is_literal(lt) {
            *r = self.coerce(r.clone(), lt, r.span);
            return if r.ty == ERROR { None } else { Some(lt) };
        }
        if lt == INT_LIT && rt == FLOAT_LIT {
            *l = self.coerce(l.clone(), FLOAT_LIT, l.span);
            return Some(FLOAT_LIT);
        }
        if lt == FLOAT_LIT && rt == INT_LIT {
            *r = self.coerce(r.clone(), FLOAT_LIT, r.span);
            return Some(FLOAT_LIT);
        }
        // Lossless widening between concrete numbers.
        match (self.p.types.kind(lt).clone(), self.p.types.kind(rt).clone()) {
            (TyKind::Int(a), TyKind::Int(b)) => {
                if a.widens_to(b) {
                    *l = self.mk(ExprKind::Widen(Box::new(l.clone())), rt, l.span);
                    return Some(rt);
                }
                if b.widens_to(a) {
                    *r = self.mk(ExprKind::Widen(Box::new(r.clone())), lt, r.span);
                    return Some(lt);
                }
            }
            (TyKind::Float(FloatTy::F32), TyKind::Float(FloatTy::F64)) => {
                *l = self.mk(ExprKind::Widen(Box::new(l.clone())), rt, l.span);
                return Some(rt);
            }
            (TyKind::Float(FloatTy::F64), TyKind::Float(FloatTy::F32)) => {
                *r = self.mk(ExprKind::Widen(Box::new(r.clone())), lt, r.span);
                return Some(lt);
            }
            _ => {}
        }
        let (ln, rn) = (self.ty_name(lt), self.ty_name(rt));
        let d = self.err("V0204", span, format!("mismatched operand types `{ln}` and `{rn}`"), format!("`{ln}` {} `{rn}`", op.symbol()));
        d.help.push("convert one side explicitly with `as`, e.g. `x as f64`".into());
        None
    }

    fn check_cast(&mut self, inner: &ast::Expr, ty: &ast::TypeExpr, span: Span) -> Expr {
        let target = self.resolve_type(ty);
        let e = self.check_expr(inner, Some(target));
        if e.ty == ERROR || target == ERROR {
            return self.error_expr(span);
        }
        // `65 as char`: a literal code point, checked now.
        if matches!(self.p.types.kind(e.ty), TyKind::IntLit) && matches!(self.p.types.kind(target), TyKind::Char) {
            if let ExprKind::Int(v) = e.kind {
                if u32::try_from(v).ok().and_then(char::from_u32).is_some() {
                    return self.mk(ExprKind::Char(v as u32), target, span);
                }
                self.err("V0227", inner.span, format!("{v} is not a Unicode scalar value"), "not a valid `char`")
                    .help("a `char` is 0 to 0x10FFFF, excluding the surrogates 0xD800 to 0xDFFF");
                return self.error_expr(span);
            }
        }
        let float_to_int = matches!(self.p.types.kind(e.ty), TyKind::FloatLit) && matches!(self.p.types.kind(target), TyKind::Int(_));
        let e = if self.p.types.is_literal(e.ty) && !float_to_int {
            return self.coerce(e, target, span);
        } else if float_to_int {
            // `3.99 as i32`: the literal is an f64, then truncated like any float.
            self.default_literal(e)
        } else {
            e
        };
        let from = self.p.types.kind(e.ty).clone();
        let to = self.p.types.kind(target).clone();
        if e.ty == target {
            return e;
        }
        let kind = match (&from, &to) {
            (TyKind::Int(a), TyKind::Int(b)) => {
                if a.widens_to(*b) {
                    return self.mk(ExprKind::Widen(Box::new(e)), target, span);
                }
                CastKind::Int
            }
            (TyKind::Int(_), TyKind::Float(_)) => CastKind::IntToFloat,
            (TyKind::Float(_), TyKind::Int(_)) => CastKind::FloatToInt,
            (TyKind::Float(_), TyKind::Float(_)) => CastKind::Float,
            (TyKind::Char, TyKind::Int(_)) => CastKind::CharToInt,
            (TyKind::Int(_), TyKind::Char) => CastKind::IntToChar,
            (TyKind::Bool, TyKind::Int(_)) => CastKind::BoolToInt,
            (TyKind::Adt(a, _), TyKind::Int(_)) if matches!(self.p.adts[a.0 as usize].kind, AdtKind::Enum { has_payload: false, .. }) => CastKind::EnumToInt,
            (TyKind::Adt(a, _), _) if matches!(self.p.adts[a.0 as usize].kind, AdtKind::Distinct(inner) if inner == target) => CastKind::Distinct,
            (_, TyKind::Adt(a, _)) if matches!(self.p.adts[a.0 as usize].kind, AdtKind::Distinct(inner) if inner == e.ty) => CastKind::Distinct,
            (TyKind::Ptr(_), TyKind::Ptr(_)) | (TyKind::Ptr(_), TyKind::Int(IntTy::Usize)) | (TyKind::Int(IntTy::Usize), TyKind::Ptr(_)) => {
                if self.fsr().unsafe_depth == 0 && !matches!((&from, &to), (TyKind::Ptr(_), TyKind::Int(IntTy::Usize))) {
                    self.err("V0803", span, "pointer casts require `unsafe`", "unsafe cast").help("wrap the cast in `unsafe [ ... ]`");
                }
                CastKind::Ptr
            }
            _ => {
                let (fname, tname) = (self.ty_name(e.ty), self.ty_name(target));
                let d = self.err("V0222", span, format!("cannot convert `{fname}` to `{tname}` with `as`"), "invalid conversion");
                if matches!(to, TyKind::Adt(..)) && matches!(from, TyKind::Int(_)) {
                    d.help.push("convert integers to enums with a `match`".into());
                } else if to == TyKind::Str || from == TyKind::Str {
                    d.help.push("use `strings.from(value)` or `strings.parse_int(text)`".into());
                }
                return self.error_expr(span);
            }
        };
        self.mk(ExprKind::Cast(Box::new(e), kind), target, span)
    }

    fn check_array(&mut self, items: &[ast::Expr], span: Span, expected: Option<TyId>) -> Expr {
        let expected_kind = expected.map(|t| self.p.types.kind(t).clone());
        // Aggregate initialization of a structure: `position: vec3 = [0, 0, 0]`.
        if let Some(TyKind::Adt(a, _)) = &expected_kind {
            let def = self.p.adts[a.0 as usize].clone();
            if matches!(def.kind, AdtKind::Struct) {
                let target = expected.unwrap();
                if !def.components.is_empty() || def.init.is_some() {
                    self.err("V0223", span, format!("`{}` cannot be built from an array literal", def.name), "has an `init` or components")
                        .help(format!("construct it with `{}(...)`", def.name));
                    return self.error_expr(span);
                }
                if items.len() != def.fields.len() {
                    self.err(
                        "V0223",
                        span,
                        format!("`{}` has {} fields, but the literal has {} values", def.name, def.fields.len(), items.len()),
                        "wrong number of values",
                    );
                    return self.error_expr(span);
                }
                let (_, subst) = self.p.adt_subst(target).unwrap();
                let mut fields = Vec::new();
                for (item, fd) in items.iter().zip(&def.fields) {
                    if !self.member_visible(*a, fd.public, fd.private) {
                        self.err("V0506", item.span, format!("field `{}` is private", fd.name), "cannot initialize");
                    }
                    let fty = self.p.types.subst(fd.ty, &subst);
                    let v = self.check_expr(item, Some(fty));
                    let v = self.coerce_owned(v, fty, item.span);
                    fields.push(v);
                }
                let gargs = match self.p.types.kind(target) {
                    TyKind::Adt(_, a) => a.clone(),
                    _ => Vec::new(),
                };
                return self.mk(ExprKind::Struct { adt: *a, gargs, fields, components: Vec::new() }, target, span);
            }
        }
        let elem_expected = match &expected_kind {
            Some(TyKind::Array(el, _)) | Some(TyKind::Span(el)) => Some(*el),
            _ => None,
        };
        let mut out = Vec::new();
        let mut elem = elem_expected;
        for item in items {
            let v = self.check_expr(item, elem);
            let v = match elem {
                Some(t) if !self.p.types.is_literal(t) => self.coerce_owned(v, t, item.span),
                _ => v,
            };
            if (elem.is_none() || elem.is_some_and(|t| self.p.types.is_literal(t))) && (!self.p.types.is_literal(v.ty) || elem.is_none()) {
                elem = Some(v.ty);
            }
            out.push(v);
        }
        let mut elem = elem.unwrap_or(I32);
        if self.p.types.is_literal(elem) {
            elem = match elem {
                FLOAT_LIT => F64,
                INT_LIT => {
                    if out.iter().all(|e| matches!(e.kind, ExprKind::Int(v) if v >= i32::MIN as i128 && v <= i32::MAX as i128)) {
                        I32
                    } else {
                        I64
                    }
                }
                _ => elem,
            };
        }
        let out: Vec<Expr> = out
            .into_iter()
            .map(|e| {
                let s = e.span;
                self.coerce(e, elem, s)
            })
            .collect();
        if let Some(TyKind::Array(_, Len::Known(n))) = &expected_kind {
            if *n as usize != out.len() {
                self.err("V0223", span, format!("expected an array of {n} elements, found {}", out.len()), "wrong length");
            }
        }
        let ty = self.p.types.array(elem, out.len() as u64);
        self.mk(ExprKind::Array(out), ty, span)
    }

    fn check_try(&mut self, inner: &ast::Expr, span: Span) -> Expr {
        let e = self.check_expr(inner, None);
        if e.ty == ERROR {
            return e;
        }
        if self.fsr().regions > 0 {
            self.err("V0605", span, "`try` cannot leave a region", "inside a region")
                .help("handle the error inside the region with `match`, or compute the fallible value before the region");
        }
        if self.fsr().defer_depth > 0 {
            self.err("V0224", span, "`try` cannot be used inside `defer`", "inside defer");
        }
        match self.p.types.kind(e.ty).clone() {
            TyKind::Result(ok, err) => {
                let fn_err = self.fsr().err;
                match fn_err {
                    Some(fe) if fe == err => {}
                    Some(fe) => {
                        let (a, b) = (self.ty_name(err), self.ty_name(fe));
                        self.err("V0225", span, format!("`try` propagates `{a}`, but this function fails with `{b}`"), "different error types")
                            .help(format!("convert the error with `match`, or change the function to `! {a}`"));
                    }
                    None => {
                        let a = self.ty_name(err);
                        self.err("V0225", span, "`try` needs the enclosing function to return an error", "function cannot fail")
                            .help(format!("declare the error type: `-> T ! {a}`, or handle the error with `match`"));
                    }
                }
                self.mk(ExprKind::Try(Box::new(e)), ok, span)
            }
            TyKind::Optional(inner) => {
                if !matches!(self.p.types.kind(self.fsr().ret), TyKind::Optional(_)) {
                    self.err("V0225", span, "`try` on an optional value needs the function to return an optional", "function does not return an optional")
                        .help("use `value ?? default` or `match` instead");
                }
                self.mk(ExprKind::Try(Box::new(e)), inner, span)
            }
            _ => {
                let tn = self.ty_name(e.ty);
                self.err("V0225", span, format!("`try` needs a fallible value (`T ! E` or `T?`), found `{tn}`"), "cannot fail");
                self.error_expr(span)
            }
        }
    }

    fn check_spawn(&mut self, inner: &ast::Expr, span: Span) -> Expr {
        if self.p.target.freestanding {
            self.err("V0701", span, "`spawn` needs threads, which freestanding builds do not have", "no threads");
        }
        let call = self.check_expr(inner, None);
        if call.ty == ERROR {
            return call;
        }
        let ExprKind::Call { func, gargs, args } = call.kind else {
            self.err("V0702", inner.span, "`spawn` needs a function call", "not a call").help("write `spawn work(arguments)`");
            return self.error_expr(span);
        };
        let def = self.p.funcs[func.0 as usize].clone();
        if def.receiver.is_some() {
            self.err("V0702", inner.span, "`spawn` cannot start a method; spawn a function", "method call");
        }
        for (a, p) in args.iter().zip(&def.params) {
            if p.mode == ParamMode::Mut {
                self.err("V0703", a.span, "a spawned task cannot borrow a value mutably", "`mut` argument")
                    .help("pass the value with `own`, or give each task its own data");
            }
            if matches!(self.p.types.kind(a.ty), TyKind::Ptr(_)) && self.fsr().unsafe_depth == 0 {
                self.err("V0703", a.span, "passing a raw pointer to a task requires `unsafe`", "raw pointer");
            }
        }
        self.fs().effects.spawns = true;
        let ty = self.p.types.intern(TyKind::Task(call.ty));
        self.mk(ExprKind::Spawn { func, gargs, args }, ty, span)
    }

    fn check_await(&mut self, items: &[ast::Expr], span: Span) -> Expr {
        if items.len() == 1 {
            let t = self.check_expr(&items[0], None);
            let TyKind::Task(result) = self.p.types.kind(t.ty).clone() else {
                if t.ty != ERROR {
                    let tn = self.ty_name(t.ty);
                    self.err("V0704", items[0].span, format!("`await` needs a task, found `{tn}`"), "not a task");
                }
                return self.error_expr(span);
            };
            let t = self.consume(t);
            return self.mk(ExprKind::Await(Box::new(t)), result, span);
        }
        // `await [a, b]` joins several tasks; results are discarded.
        let mut stmts = Vec::new();
        for item in items {
            let t = self.check_expr(item, None);
            if !matches!(self.p.types.kind(t.ty), TyKind::Task(_)) {
                if t.ty != ERROR {
                    let tn = self.ty_name(t.ty);
                    self.err("V0704", item.span, format!("`await` needs tasks, found `{tn}`"), "not a task");
                }
                continue;
            }
            let t = self.consume(t);
            let s = t.span;
            let res = match self.p.types.kind(t.ty) {
                TyKind::Task(r) => *r,
                _ => VOID,
            };
            stmts.push(Stmt { kind: StmtKind::Expr(self.mk(ExprKind::Await(Box::new(t)), res, s)), span: s });
        }
        self.mk(ExprKind::Block(Box::new(Block { stmts, locals: Vec::new(), span })), VOID, span)
    }

    // ----- conversions ----------------------------------------------------

    /// Picks the default type for an unconstrained literal.
    pub fn default_literal(&mut self, e: Expr) -> Expr {
        match e.ty {
            INT_LIT => {
                let fits_i32 = matches!(e.kind, ExprKind::Int(v) if v >= i32::MIN as i128 && v <= i32::MAX as i128);
                let target = if fits_i32 || !matches!(e.kind, ExprKind::Int(_)) { I32 } else { I64 };
                let s = e.span;
                self.coerce(e, target, s)
            }
            FLOAT_LIT => {
                let s = e.span;
                self.coerce(e, F64, s)
            }
            NONE_LIT => {
                self.err("V0226", e.span, "cannot infer the type of `none`", "unknown optional type").help("annotate the variable: `value: i32? = none`");
                self.error_expr(e.span)
            }
            NULL_LIT => {
                self.err("V0226", e.span, "cannot infer the type of `null`", "unknown pointer type").help("annotate the variable: `p: ptr[u8] = null`");
                self.error_expr(e.span)
            }
            _ => e,
        }
    }

    /// Like `coerce`, but the value is stored (moved) into the target.
    pub fn coerce_owned(&mut self, e: Expr, target: TyId, span: Span) -> Expr {
        let e = self.coerce(e, target, span);
        self.consume(e)
    }

    /// Marks a value as moved when it is a whole local of a type that cannot be copied.
    pub fn consume(&mut self, e: Expr) -> Expr {
        if e.ty == ERROR || !self.p.needs_drop(e.ty) {
            return e;
        }
        match &e.kind {
            ExprKind::Local(l) => {
                let l = *l;
                let local = self.local(l).clone();
                if local.is_ref {
                    self.err("V0305", e.span, format!("cannot move out of `{}`, which is a reference", local.name), "borrowed");
                    return e;
                }
                if let Some(mode) = local.param {
                    if mode != ParamMode::Own && Some(l) != self.fsr().self_local.filter(|_| self.fsr().kind == FuncKind::Init) {
                        let name = if local.name == "self" { "self".to_string() } else { local.name.clone() };
                        let tn = self.p.ty_name(local.ty);
                        let d = self.err("V0305", e.span, format!("cannot move out of borrowed parameter `{name}`"), "parameter is borrowed");
                        if name == "self" {
                            d.help.push("declare a consuming method: `func name(own self)`".into());
                        } else {
                            d.help.push(format!("take ownership: `own {name}: {tn}`"));
                        }
                        return e;
                    }
                }
                self.check_not_borrowed(l, e.span, "move");
                let (ty, span) = (e.ty, e.span);
                self.mk(ExprKind::Move(l), ty, span)
            }
            ExprKind::Field(..) | ExprKind::Index(..) | ExprKind::Component(..) | ExprKind::Deref(..) | ExprKind::Global(_) => {
                let tn = self.ty_name(e.ty);
                self.err("V0305", e.span, format!("cannot move a `{tn}` out of a field, element or reference"), "would leave a hole")
                    .help("move the whole value, or use `memory.replace(place, new_value)` to take it out");
                e
            }
            // Wrapping a value in `some(...)` or a success result moves it.
            ExprKind::WrapSome(_) | ExprKind::WrapOk(_) => {
                let Expr { kind, ty, span } = e;
                match kind {
                    ExprKind::WrapSome(inner) => {
                        let inner = self.consume(*inner);
                        Expr { kind: ExprKind::WrapSome(Box::new(inner)), ty, span }
                    }
                    ExprKind::WrapOk(inner) => {
                        let inner = self.consume(*inner);
                        Expr { kind: ExprKind::WrapOk(Box::new(inner)), ty, span }
                    }
                    _ => unreachable!(),
                }
            }
            _ => e,
        }
    }

    pub fn coerce_return(&mut self, e: Expr, span: Span) -> Expr {
        let ret = self.fsr().ret;
        let err = self.fsr().err;
        if let Some(err_ty) = err {
            let _ = err_ty;
        }
        let e = self.coerce(e, ret, span);
        self.consume(e)
    }

    /// Applies implicit conversions so `e` has type `target`, or reports an error.
    pub fn coerce(&mut self, e: Expr, target: TyId, span: Span) -> Expr {
        if e.ty == target || e.ty == ERROR || target == ERROR {
            return e;
        }
        if e.ty == NEVER {
            return Expr { ty: target, ..e };
        }
        let from = self.p.types.kind(e.ty).clone();
        let to = self.p.types.kind(target).clone();
        match (&from, &to) {
            (TyKind::IntLit, TyKind::Int(it)) => {
                let it = *it;
                if let Some(v) = literal_value(&e) {
                    if v < it.min() || v > it.max() {
                        self.err("V0227", e.span, format!("literal {v} does not fit in `{}`", it.name()), format!("range is {}..={}", it.min(), it.max()));
                        return self.error_expr(span);
                    }
                }
                return retype(e, target);
            }
            (TyKind::IntLit, TyKind::Float(_)) | (TyKind::FloatLit, TyKind::Float(_)) => return retype_float(e, target),
            (TyKind::IntLit, TyKind::FloatLit) => return retype_float(e, FLOAT_LIT),
            (TyKind::NoneLit, TyKind::Optional(_)) => return Expr { kind: ExprKind::None, ty: target, span: e.span },
            (TyKind::NullLit, TyKind::Ptr(_) | TyKind::Func(..)) => {
                self.check_null_func(target, e.span);
                return Expr { kind: ExprKind::Null, ty: target, span: e.span };
            }
            (TyKind::Int(a), TyKind::Int(b)) if a.widens_to(*b) => return self.mk(ExprKind::Widen(Box::new(e)), target, span),
            (TyKind::Float(FloatTy::F32), TyKind::Float(FloatTy::F64)) => return self.mk(ExprKind::Widen(Box::new(e)), target, span),
            (TyKind::Never, _) => return e,
            _ => {}
        }
        // Optional wrapping.
        if let TyKind::Optional(inner) = to {
            if e.ty != NONE_LIT {
                let v = self.coerce(e, inner, span);
                if v.ty == ERROR {
                    return v;
                }
                let s = v.span;
                return self.mk(ExprKind::WrapSome(Box::new(v)), target, s);
            }
        }
        // Result wrapping (success values).
        if let TyKind::Result(ok, _) = to {
            let v = self.coerce(e, ok, span);
            if v.ty == ERROR {
                return v;
            }
            let s = v.span;
            return self.mk(ExprKind::WrapOk(Box::new(v)), target, s);
        }
        // References: a place converts to `ref[T]` implicitly (borrowing).
        if let TyKind::Ref(inner) = to {
            if is_place(&e) && self.p.strip_ref(e.ty) == inner {
                let v = self.coerce(e.clone(), inner, span);
                if v.ty == inner {
                    let s = v.span;
                    return self.mk(ExprKind::RefOf(Box::new(v)), target, s);
                }
            }
        }
        if let TyKind::Ref(inner) = from {
            let s = e.span;
            let d = self.mk(ExprKind::Deref(Box::new(e)), inner, s);
            return self.coerce(d, target, span);
        }
        // Views.
        if let TyKind::Span(el) = to {
            if let TyKind::Array(ael, _) = from {
                if ael == el {
                    let s = e.span;
                    return self.mk(ExprKind::ArrayToSpan(Box::new(e)), target, s);
                }
            }
            if let Some(view) = self.view_as_span(e.clone(), span) {
                if view.ty == target {
                    return view;
                }
            }
        }
        if to == TyKind::Str && self.is_stringish(e.ty) {
            let v = self.coerce_to_str(e.clone());
            if v.ty == STR {
                return v;
            }
        }
        // Composition: a composite converts to one of its components when borrowed.
        if let (TyKind::Adt(a, _), TyKind::Adt(..)) = (&from, &to) {
            let def = self.p.adts[a.0 as usize].clone();
            for (ci, c) in def.components.iter().enumerate() {
                let (_, subst) = self.p.adt_subst(e.ty).unwrap();
                let cty = self.p.types.subst(*c, &subst);
                if cty == target {
                    return self.component_expr(e, ci as u32, span);
                }
            }
        }
        // Dynamic dispatch.
        if let TyKind::Dyn(iface) = to {
            if super::super::collect::implements(self.p, e.ty, iface) && !matches!(from, TyKind::Param(_)) {
                let ty = e.ty;
                let s = e.span;
                return self.mk(ExprKind::ToDyn(Box::new(e), iface, ty), target, s);
            }
        }
        let (fname, tname) = (self.ty_name(e.ty), self.ty_name(target));
        let both_numeric = self.p.types.is_numeric(e.ty) && self.p.types.is_numeric(target);
        let str_to_int = e.ty == STR && self.p.types.is_int(target);
        let d = self.err("V0204", e.span, "incompatible types", format!("expected {tname}, found {fname}"));
        if both_numeric {
            d.help.push(format!("convert explicitly: `value as {tname}`"));
        } else if str_to_int {
            d.help.push("use an integer value or change the declared type".into());
        } else if matches!(from, TyKind::Optional(_)) {
            d.help.push("unwrap the optional with `match`, `??` or `.unwrap()`".into());
        } else if matches!(from, TyKind::Result(..)) {
            d.help.push("handle the error with `try` or `match`".into());
        }
        self.error_expr(span)
    }

    /// `Buffer[T]`, `List[T]` and other `AsSpan` types viewed as `span[T]`.
    pub fn view_as_span(&mut self, e: Expr, span: Span) -> Option<Expr> {
        let iface = self.p.lang.as_span?;
        let (imp, subst) = super::super::collect::find_impl(self.p, iface, e.ty)?;
        let func = self.p.impls[imp.0 as usize].methods.get("as_span").copied()?;
        let gargs = self.p.method_gargs(func, e.ty);
        let ret = self.p.funcs[func.0 as usize].ret;
        let ret = self.p.types.subst(ret, &subst);
        Some(self.mk(ExprKind::Call { func, gargs, args: vec![e] }, ret, span))
    }
}

pub(crate) enum PathRes {
    Module(ModuleId),
    Type(TyId),
}

pub fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Local(_) | ExprKind::Global(_) => true,
        ExprKind::Field(b, _) | ExprKind::Component(b, _) => is_place(b) || matches!(b.kind, ExprKind::Deref(_)),
        ExprKind::Index(b, _) => is_place(b) || matches!(b.ty, _ if true),
        ExprKind::PtrIndex(..) | ExprKind::Deref(_) | ExprKind::VariantField(..) => true,
        _ => false,
    }
}

fn literal_value(e: &Expr) -> Option<i128> {
    match &e.kind {
        ExprKind::Int(v) => Some(*v),
        _ => None,
    }
}

fn retype(mut e: Expr, ty: TyId) -> Expr {
    e.ty = ty;
    e
}

fn retype_float(e: Expr, ty: TyId) -> Expr {
    match e.kind {
        ExprKind::Int(v) => Expr { kind: ExprKind::Float(v as f64), ty, span: e.span },
        kind => Expr { kind, ty, span: e.span },
    }
}

enum Folded {
    Int(i128),
    Bool(bool),
}

fn fold_int(op: BinOp, a: i128, b: i128) -> Option<Folded> {
    Some(match op {
        BinOp::Add => Folded::Int(a.checked_add(b)?),
        BinOp::Sub => Folded::Int(a.checked_sub(b)?),
        BinOp::Mul => Folded::Int(a.checked_mul(b)?),
        BinOp::Div if b != 0 => Folded::Int(a / b),
        BinOp::Rem if b != 0 => Folded::Int(a % b),
        BinOp::BitAnd => Folded::Int(a & b),
        BinOp::BitOr => Folded::Int(a | b),
        BinOp::BitXor => Folded::Int(a ^ b),
        BinOp::Shl if (0..64).contains(&b) => Folded::Int(a.checked_shl(b as u32)?),
        BinOp::Shr if (0..64).contains(&b) => Folded::Int(a >> b),
        BinOp::Eq => Folded::Bool(a == b),
        BinOp::Ne => Folded::Bool(a != b),
        BinOp::Lt => Folded::Bool(a < b),
        BinOp::Le => Folded::Bool(a <= b),
        BinOp::Gt => Folded::Bool(a > b),
        BinOp::Ge => Folded::Bool(a >= b),
        _ => return None,
    })
}
