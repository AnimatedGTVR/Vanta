//! Statements, blocks, patterns, `match`, claims, regions, and the
//! mutability and borrow rules that make views safe.

use super::call::place_root;
use super::expr::is_place;
use super::*;
use crate::syntax::ast::{AssignOp, BinOp, ExprKind as E, PatternKind, StmtKind as S};

impl<'p> Checker<'p> {
    pub fn check_block_in_scope(&mut self, b: &ast::Block) -> Block {
        self.push_scope();
        let mut stmts = Vec::new();
        let mut diverged = false;
        for s in &b.stmts {
            if diverged {
                self.warn("V0002", s.span, "unreachable statement", "never runs").help("remove it, or move it before the `return`/`break`");
                diverged = false;
            }
            let ts = self.check_stmt(s);
            if let Some(ts) = ts {
                if stmt_diverges(&ts) || matches!(ts.kind, StmtKind::Break | StmtKind::Continue | StmtKind::Yield(_)) {
                    diverged = true;
                }
                stmts.push(ts);
            }
        }
        let locals = self.pop_scope();
        Block { stmts, locals, span: b.span }
    }

    fn stmt(&self, kind: StmtKind, span: Span) -> Option<Stmt> {
        Some(Stmt { kind, span })
    }

    pub fn check_stmt(&mut self, s: &ast::Stmt) -> Option<Stmt> {
        let span = s.span;
        match &s.kind {
            S::Expr(e) => {
                let v = if let E::Match(scrut, arms) = &e.kind { self.check_match(scrut, arms, e.span, None, true) } else { self.check_expr(e, None) };
                if matches!(self.p.types.kind(v.ty), TyKind::Result(..)) {
                    self.err("V0239", e.span, "the error result of this call is ignored", "unhandled error")
                        .help("propagate it with `try`, or handle it with `match`");
                } else if matches!(v.kind, ExprKind::Binary(..) | ExprKind::Local(_) | ExprKind::Int(_) | ExprKind::Field(..)) && v.ty != ERROR {
                    self.warn("V0003", e.span, "this value is computed and then discarded", "unused value");
                } else if matches!(self.p.types.kind(v.ty), TyKind::Task(_)) {
                    self.err("V0705", e.span, "a spawned task must be kept and awaited", "task dropped immediately")
                        .help("write `task t = spawn work()` and later `await t`");
                }
                let v = self.default_literal(v);
                self.stmt(StmtKind::Expr(v), span)
            }
            S::Assign { target, op, value } => self.check_assign(target, *op, value, span),
            S::Decl { name, ty, value, mutable } => self.check_decl(name, ty.as_ref(), value.as_ref(), *mutable, span),
            S::Const { name, ty, value } => {
                let expected = ty.as_ref().map(|t| self.resolve_type(t));
                let e = self.check_expr(value, expected);
                let e = match expected {
                    Some(t) => self.coerce(e, t, value.span),
                    None => self.default_literal(e),
                };
                self.prepare_const_calls(&e);
                let e = match super::super::consteval::eval_const(self.p, &e) {
                    // Use the computed value, so the program does not compute it again.
                    Ok(v) => match v {
                        Value::Int(i) => Expr { kind: ExprKind::Int(i), ..e },
                        Value::Float(f) => Expr { kind: ExprKind::Float(f), ..e },
                        Value::Bool(b) => Expr { kind: ExprKind::Bool(b), ..e },
                        Value::Char(c) => Expr { kind: ExprKind::Char(c), ..e },
                        _ => e,
                    },
                    Err(msg) => {
                        self.err("V0403", value.span, "constant value must be computable at compile time", msg);
                        e
                    }
                };
                let l = self.declare_local(&name.name, e.ty, name.span, None);
                self.stmt(StmtKind::Let(l, Some(e)), span)
            }
            S::Task { name, value } => {
                let e = self.check_expr(value, None);
                if !matches!(self.p.types.kind(e.ty), TyKind::Task(_)) && e.ty != ERROR {
                    self.err("V0704", value.span, "`task` needs a `spawn` expression", "not a task").help(format!("write `task {} = spawn work()`", name.name));
                }
                let l = self.declare_local(&name.name, e.ty, name.span, None);
                self.bind_view(l, &e, name.span);
                self.stmt(StmtKind::Let(l, Some(e)), span)
            }
            S::Return(value) => {
                if self.fsr().regions > 0 {
                    self.err("V0605", span, "`return` cannot leave a region", "inside a region")
                        .help("produce the region's result with `yield` and return after the region");
                }
                if self.fsr().defer_depth > 0 {
                    self.err("V0224", span, "`return` cannot be used inside `defer`", "inside defer");
                }
                let ret = self.fsr().ret;
                let kind = self.fsr().kind;
                match value {
                    Some(v) => {
                        if kind == FuncKind::Init {
                            self.err("V0204", v.span, "`init` returns the new value implicitly", "remove the value");
                            return None;
                        }
                        if ret == VOID {
                            self.check_expr(v, None);
                            self.err("V0204", v.span, "this function does not return a value", "unexpected value").help("declare a return type: `-> T`");
                            return None;
                        }
                        let e = self.check_expr(v, Some(ret));
                        let e = self.coerce_return(e, v.span);
                        self.check_return_view(&e, v.span);
                        self.stmt(StmtKind::Return(Some(e)), span)
                    }
                    None => {
                        if ret != VOID && kind != FuncKind::Init {
                            let rn = self.ty_name(ret);
                            self.err("V0204", span, format!("this function must return a `{rn}`"), "missing value");
                        }
                        self.stmt(StmtKind::Return(None), span)
                    }
                }
            }
            S::Yield(value) => {
                if self.fsr().value_blocks.is_empty() {
                    self.err("V0242", span, "`yield` is only valid in a region or a match arm block", "nothing to yield to")
                        .help("use `return` to leave a function");
                    self.check_expr(value, None);
                    return None;
                }
                if self.fsr().defer_depth > 0 {
                    self.err("V0224", span, "`yield` cannot be used inside `defer`", "inside defer");
                }
                let expected = self.fsr().value_blocks.last().unwrap().ty;
                let e = self.check_expr(value, expected);
                let e = match expected {
                    Some(t) => self.coerce_owned(e, t, value.span),
                    None => {
                        let e = self.default_literal(e);
                        let ty = e.ty;
                        self.fs().value_blocks.last_mut().unwrap().ty = Some(ty);
                        self.consume(e)
                    }
                };
                self.stmt(StmtKind::Yield(e), span)
            }
            S::Fail(value) => {
                let Some(err) = self.fsr().err else {
                    self.err("V0225", span, "`fail` needs the function to declare an error type", "function cannot fail")
                        .help("declare it: `-> T ! ErrorType`");
                    self.check_expr(value, None);
                    return None;
                };
                if self.fsr().regions > 0 {
                    self.err("V0605", span, "`fail` cannot leave a region", "inside a region");
                }
                let e = self.check_expr(value, Some(err));
                let e = self.coerce_owned(e, err, value.span);
                self.stmt(StmtKind::Fail(e), span)
            }
            S::Break | S::Continue => {
                let word = if matches!(s.kind, S::Break) { "break" } else { "continue" };
                if self.fsr().loops == 0 {
                    let msg = if self.fsr().regions > 0 { format!("`{word}` cannot leave a region") } else { format!("`{word}` outside of a loop") };
                    self.err("V0243", span, msg, "no enclosing loop");
                    return None;
                }
                if self.fsr().defer_depth > 0 {
                    self.err("V0224", span, format!("`{word}` cannot be used inside `defer`"), "inside defer");
                }
                self.stmt(if word == "break" { StmtKind::Break } else { StmtKind::Continue }, span)
            }
            S::Defer(inner) => {
                self.fs().defer_depth += 1;
                let saved_loops = self.fsr().loops;
                self.fs().loops = 0;
                let block = match &inner.kind {
                    S::Block(b) => self.check_block_in_scope(b),
                    _ => {
                        let b = ast::Block { stmts: vec![(**inner).clone()], span: inner.span };
                        self.check_block_in_scope(&b)
                    }
                };
                self.fs().loops = saved_loops;
                self.fs().defer_depth -= 1;
                self.stmt(StmtKind::Defer(block), span)
            }
            S::When { cond, then, otherwise } => self.check_when(cond, then, otherwise.as_ref(), span),
            S::While { cond, body, tactics } => {
                let c = self.check_expr(cond, Some(BOOL));
                let c = self.coerce(c, BOOL, cond.span);
                let file = self.file();
                let tactics = Collector::new(self.p, self.diags).tactics(tactics, file, super::super::collect::TacticSite::Loop);
                self.check_loop_tactics(&tactics, span, true);
                self.fs().loops += 1;
                let b = self.check_block_in_scope(body);
                self.fs().loops -= 1;
                self.stmt(StmtKind::While(c, b, tactics), span)
            }
            S::Each { binding, iter, body, tactics } => self.check_each(binding, iter, body, tactics, span),
            S::Claim { mutable, targets, body } => self.check_claim(*mutable, targets, body, span),
            S::Region { name, body, output, tactics } => self.check_region(name, body, output.as_ref(), tactics, span),
            S::Unsafe(b) => {
                self.fs().unsafe_depth += 1;
                self.fs().effects.impure = true;
                let block = self.check_block_in_scope(b);
                self.fs().unsafe_depth -= 1;
                self.stmt(StmtKind::Unsafe(block), span)
            }
            S::Assert { cond, message } => {
                let c = self.check_expr(cond, Some(BOOL));
                let c = self.coerce(c, BOOL, cond.span);
                let m = message.as_ref().map(|m| {
                    let v = self.check_expr(m, Some(STR));
                    self.coerce(v, STR, m.span)
                });
                let text = self.source_text(cond.span);
                self.stmt(StmtKind::Assert(c, m, text), span)
            }
            S::CompileWhen { cond, then, otherwise } => {
                let file = self.file();
                let chosen = Collector::new(self.p, self.diags).eval_target_cond(cond, file);
                match chosen {
                    Some(true) => {
                        let b = self.check_block_in_scope(then);
                        self.stmt(StmtKind::Block(b), span)
                    }
                    Some(false) => otherwise.as_ref().map(|o| {
                        let b = self.check_block_in_scope(o);
                        Stmt { kind: StmtKind::Block(b), span }
                    }),
                    None => None,
                }
            }
            S::Compile(b) => {
                for st in &b.stmts {
                    match &st.kind {
                        S::Assert { cond, message } => {
                            let c = self.check_expr(cond, Some(BOOL));
                            let c = self.coerce(c, BOOL, cond.span);
                            self.prepare_const_calls(&c);
                            match super::super::consteval::eval_const(self.p, &c) {
                                Ok(Value::Bool(true)) => {}
                                Ok(_) => {
                                    let text = self.source_text(cond.span);
                                    let msg = match message.as_ref().map(|m| &m.kind) {
                                        Some(E::Str(s)) => s.clone(),
                                        _ => format!("assertion `{text}` failed"),
                                    };
                                    self.err("V0404", cond.span, format!("compile-time assertion failed: {msg}"), "evaluated to false");
                                }
                                Err(msg) => {
                                    self.err("V0403", cond.span, "assertion cannot be evaluated at compile time", msg);
                                }
                            }
                        }
                        _ => {
                            self.err("V0407", st.span, "only `assert` is allowed in a `compile` block inside a function", "not a compile-time statement");
                        }
                    }
                }
                None
            }
            S::Block(b) => {
                let block = self.check_block_in_scope(b);
                self.stmt(StmtKind::Block(block), span)
            }
        }
    }

    /// `name: T = value`, `mut name = value`, `mut buf: u8[64]`.
    fn check_decl(&mut self, name: &ast::Ident, ty: Option<&ast::TypeExpr>, value: Option<&ast::Expr>, mutable: bool, span: Span) -> Option<Stmt> {
        if let Some(prev) = self.find_local(&name.name) {
            let in_block = self.fsr().scopes.last().unwrap().names.contains_key(&name.name);
            let prev_span = self.local(prev).span;
            let file = self.file();
            let d =
                self.err("V0504", name.span, format!("`{}` is already declared{}", name.name, if in_block { " in this block" } else { "" }), "declared again");
            d.secondary.push(crate::diag::Label { file, span: prev_span, text: "first declared here".into() });
            d.help.push(format!("assign to change it: `{} = ...`, or choose another name", name.name));
        }
        let (l, init) = match ty {
            Some(ty) => {
                let t = self.resolve_type(ty);
                let init = match value {
                    Some(v) => {
                        let e = self.check_expr(v, Some(t));
                        let e = self.coerce_owned(e, t, v.span);
                        Some(e)
                    }
                    None => {
                        if !self.has_zero(t) {
                            let tn = self.ty_name(t);
                            self.err("V0235", name.span, format!("`{tn}` has no zero value; give `{}` an initial value", name.name), "uninitialized");
                        }
                        None
                    }
                };
                if matches!(self.p.types.kind(t), TyKind::Void) {
                    self.err("V0241", name.span, "a variable cannot have type `void`", "void variable");
                }
                let l = self.declare_local(&name.name, t, name.span, None);
                if let Some(init) = &init {
                    self.bind_view(l, init, name.span);
                }
                (l, init)
            }
            None => {
                let value = value?;
                let e = self.check_expr(value, None);
                let e = self.default_literal(e);
                if e.ty == VOID {
                    self.err("V0241", value.span, "this expression has no value", "returns nothing");
                    return None;
                }
                let e = self.consume(e);
                let t = if e.ty == NEVER { ERROR } else { e.ty };
                let l = self.declare_local(&name.name, t, name.span, None);
                self.bind_view(l, &e, name.span);
                (l, Some(e))
            }
        };
        let info = &mut self.fs().info[l.0 as usize];
        // Without a value (`x: i32`, `buf: u8[64]`) the variable is set later by assignment.
        info.immutable = !mutable && value.is_some();
        info.declared_with_mut = mutable;
        self.stmt(StmtKind::Let(l, init), span)
    }

    fn check_assign(&mut self, target: &ast::Expr, op: AssignOp, value: &ast::Expr, span: Span) -> Option<Stmt> {
        // A bare name that is not bound yet declares a local.
        if let (E::Ident(name), AssignOp::Set) = (&target.kind, op) {
            match self.lookup_value(name) {
                None => {
                    let e = self.check_expr(value, None);
                    let e = self.default_literal(e);
                    if e.ty == VOID {
                        self.err("V0241", value.span, "this expression has no value", "returns nothing");
                        return None;
                    }
                    let e = self.consume(e);
                    let ty = if e.ty == NEVER { ERROR } else { e.ty };
                    let l = self.declare_local(name, ty, target.span, None);
                    self.bind_view(l, &e, target.span);
                    // Declared by assignment: it cannot change; `mut name = value` declares one that can.
                    self.fs().info[l.0 as usize].immutable = true;
                    return self.stmt(StmtKind::Let(l, Some(e)), span);
                }
                Some(ValueRes::Symbol(Symbol::Global(g))) if !self.p.globals[g.0 as usize].mutable => {
                    self.err("V0310", target.span, format!("cannot assign to constant `{name}`"), "constant");
                    return None;
                }
                Some(ValueRes::Symbol(Symbol::Global(_))) => {}
                Some(ValueRes::Symbol(s)) => {
                    let what = match s {
                        Symbol::Module(_) => "a module",
                        Symbol::Func(_) => "a function",
                        _ => "a type",
                    };
                    self.err("V0311", target.span, format!("`{name}` is {what}; choose another variable name"), "name already in use");
                    return None;
                }
                _ => {}
            }
        }
        // Property setters: `entity.active = false`.
        if let E::Field(base, fname) = &target.kind {
            if op == AssignOp::Set && self.try_path(base).is_none() {
                let b = self.check_expr(base, None);
                let b2 = self.auto_deref(b.clone());
                if let Some((adt, subst)) = self.p.adt_subst(b2.ty) {
                    let def = self.p.adts[adt.0 as usize].clone();
                    if self.find_field(adt, &fname.name).ok().flatten().is_none() {
                        if let Some(prop) = def.properties.iter().find(|p| p.name == fname.name) {
                            let Some(setter) = prop.setter else {
                                self.err("V0520", fname.span, format!("property `{}` is read-only", fname.name), "no setter");
                                return None;
                            };
                            self.require_mutable(&b2, target.span, "set a property of");
                            let pty = self.p.types.subst(prop.ty, &subst);
                            let v = self.check_expr(value, Some(pty));
                            let v = self.coerce_owned(v, pty, value.span);
                            let gargs = match self.p.types.kind(b2.ty) {
                                TyKind::Adt(_, a) => a.clone(),
                                _ => Vec::new(),
                            };
                            let call = self.mk(ExprKind::Call { func: setter, gargs, args: vec![b2, v] }, VOID, span);
                            return self.stmt(StmtKind::Expr(call), span);
                        }
                    }
                }
                let place = self.value_field(b, fname, target.span);
                return self.finish_assign(place, op, value, span, target.span);
            }
        }
        let place = self.check_expr(target, None);
        self.finish_assign(place, op, value, span, target.span)
    }

    fn finish_assign(&mut self, place: Expr, op: AssignOp, value: &ast::Expr, span: Span, tspan: Span) -> Option<Stmt> {
        if place.ty == ERROR {
            self.check_expr(value, None);
            return None;
        }
        if !is_place(&place) {
            self.err("V0312", tspan, "cannot assign to this expression", "not a variable, field or element");
            self.check_expr(value, None);
            return None;
        }
        self.require_mutable(&place, tspan, "assign to");
        match op {
            AssignOp::Set => {
                let v = self.check_expr(value, Some(place.ty));
                let v = self.coerce_owned(v, place.ty, value.span);
                if self.p.is_view(place.ty) {
                    if let Some(root) = place_root(&place) {
                        self.rebind_view(root, &v, value.span);
                    }
                }
                if let ExprKind::Local(l) = place.kind {
                    self.mark_used(l);
                }
                self.stmt(StmtKind::Assign(place, v), span)
            }
            AssignOp::Op(bop) => {
                let ty = place.ty;
                let ok = match bop {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                        self.p.types.is_numeric(ty)
                            || matches!(self.p.types.kind(ty), TyKind::Param(p) if self.param_has(*p, &[self.p.lang.numeric, self.p.lang.integer, self.p.lang.float]))
                    }
                    _ => {
                        self.p.types.is_int(ty)
                            || (ty == BOOL && matches!(bop, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor))
                            || matches!(self.p.types.kind(ty), TyKind::Param(p) if self.param_has(*p, &[self.p.lang.integer]))
                    }
                };
                if !ok {
                    let tn = self.ty_name(ty);
                    let stringish = self.is_stringish(ty);
                    let d = self.err("V0221", span, format!("`{}=` is not defined for `{tn}`", bop.symbol()), "unsupported operator");
                    if stringish && bop == BinOp::Add {
                        d.help.push("append with `text.push(other)` on a `String`".into());
                    }
                    return None;
                }
                let amount_ty = if matches!(bop, BinOp::Shl | BinOp::Shr) { None } else { Some(ty) };
                let v = self.check_expr(value, amount_ty);
                let v = match amount_ty {
                    Some(t) => self.coerce(v, t, value.span),
                    None => self.default_literal(v),
                };
                self.stmt(StmtKind::OpAssign(bop, place, v), span)
            }
        }
    }

    fn check_when(&mut self, cond: &ast::Expr, then: &ast::Block, otherwise: Option<&ast::ElseBranch>, span: Span) -> Option<Stmt> {
        self.push_scope();
        let c = self.check_expr(cond, Some(BOOL));
        let c = self.coerce(c, BOOL, cond.span);
        let mut t = self.check_block_in_scope(then);
        let bind_locals = self.pop_scope();
        // Pattern bindings live in the `when` scope; record them on the then-block.
        let mut locals = bind_locals;
        locals.extend(t.locals);
        t.locals = locals;
        let e = match otherwise {
            Some(ast::ElseBranch::Block(b)) => Some(self.check_block_in_scope(b)),
            Some(ast::ElseBranch::When(s)) => {
                let st = self.check_stmt(s);
                Some(Block { stmts: st.into_iter().collect(), locals: Vec::new(), span: s.span })
            }
            None => None,
        };
        if let ExprKind::Bool(b) = c.kind {
            self.warn("V0004", cond.span, format!("condition is always `{b}`"), "constant condition");
        }
        self.stmt(StmtKind::When(c, t, e), span)
    }

    fn check_each(&mut self, binding: &ast::EachBinding, iter: &ast::Expr, body: &ast::Block, tactics: &[ast::Tactic], span: Span) -> Option<Stmt> {
        let file = self.file();
        let tactics = Collector::new(self.p, self.diags).tactics(tactics, file, super::super::collect::TacticSite::Loop);
        self.push_scope();
        let depth = self.depth();
        // `each ref` over a read-only collection gives read-only references.
        let mut ref_writable = true;
        // What `each ref` element references point into. Usually the collection's own
        // variable; for a collection that is itself a reference (a pattern binding such as
        // `Array(items)`), the variables it refers to.
        let mut elem_roots: Vec<LocalId> = Vec::new();
        let (kind, value_ty, root) = if let E::Range { lo, hi, inclusive } = &iter.kind {
            let (Some(lo), Some(hi)) = (lo, hi) else {
                self.err("V0213", iter.span, "a loop range needs both ends: `a..b`", "open range");
                self.pop_scope();
                return None;
            };
            if binding.by_ref {
                self.err("V0313", iter.span, "`each ref` needs a collection, not a range", "range");
            }
            let mut l = self.check_expr(lo, None);
            let mut h = self.check_expr(hi, if self.p.types.is_literal(l.ty) { None } else { Some(l.ty) });
            if self.p.types.is_literal(l.ty) && !self.p.types.is_literal(h.ty) {
                let s = l.span;
                l = self.coerce(l, h.ty, s);
            } else if self.p.types.is_literal(h.ty) {
                let target = if self.p.types.is_literal(l.ty) { I32 } else { l.ty };
                let s = l.span;
                l = self.coerce(l, target, s);
                let s = h.span;
                h = self.coerce(h, target, s);
            } else if l.ty != h.ty {
                let s = h.span;
                h = self.coerce(h, l.ty, s);
            }
            if self.p.types.as_int(l.ty).is_none() && l.ty != ERROR && l.ty != CHAR {
                let tn = self.ty_name(l.ty);
                self.err("V0244", iter.span, format!("range bounds must be integers, found `{tn}`"), "not an integer");
            }
            let ty = l.ty;
            (IterKind::Range { lo: l, hi: h, inclusive: *inclusive }, ty, None)
        } else {
            let it = self.check_expr(iter, None);
            let it = self.auto_deref(it);
            let root = place_root(&it);
            elem_roots = self.expr_roots(&it);
            match self.p.types.kind(it.ty).clone() {
                TyKind::Array(el, _) | TyKind::Span(el) => {
                    if binding.by_ref {
                        ref_writable = self.is_writable(&it, iter.span);
                    }
                    (IterKind::Span(it), el, root)
                }
                TyKind::Str => {
                    if binding.by_ref {
                        self.err("V0313", iter.span, "strings are immutable; `each ref` is not allowed", "str");
                    }
                    (IterKind::Chars(it), CHAR, root)
                }
                TyKind::Error => (IterKind::Span(it), ERROR, None),
                _ => {
                    if let Some(view) = self.view_as_span(it.clone(), iter.span) {
                        if binding.by_ref {
                            ref_writable = self.is_writable(&it, iter.span);
                        }
                        let el = match self.p.types.kind(view.ty) {
                            TyKind::Span(e) => *e,
                            _ => ERROR,
                        };
                        (IterKind::Span(view), el, root)
                    } else if let Some((next, gargs, el)) = self.find_iterator(&it) {
                        if binding.by_ref {
                            self.err("V0313", iter.span, "`each ref` is not supported for iterators", "iterator");
                        }
                        self.require_mutable(&it, iter.span, "advance the iterator");
                        (IterKind::Iterator { value: it, next, gargs }, el, root)
                    } else {
                        let tn = self.ty_name(it.ty);
                        self.err("V0245", iter.span, format!("cannot iterate over `{tn}`"), "not iterable")
                            .help("iterate over a range, array, span, str, or a type implementing `AsSpan` or `Iterator`");
                        self.pop_scope();
                        return None;
                    }
                }
            }
        };
        if !binding.by_ref && self.p.needs_drop(value_ty) && !matches!(kind, IterKind::Iterator { .. }) {
            let tn = self.ty_name(value_ty);
            self.err("V0303", binding.value.span, format!("elements of type `{tn}` cannot be copied out of the collection"), "owns a resource")
                .help("iterate by reference: `each ref item in items`");
        }
        // The collection is frozen while the loop runs.
        if let Some(r) = root {
            self.check_not_mut_borrowed(r, iter.span);
            let exclusive = binding.by_ref && ref_writable;
            self.add_borrow(r, exclusive, iter.span, depth, if exclusive { "iterated by reference" } else { "being iterated" });
        }
        let index = binding.index.as_ref().map(|i| self.declare_local(&i.name, USIZE, i.span, None));
        let vty = if binding.by_ref { self.p.types.reference(value_ty) } else { value_ty };
        let value = self.declare_local(&binding.value.name, vty, binding.value.span, None);
        if binding.by_ref {
            self.fs().locals[value.0 as usize].is_ref = true;
            self.fs().info[value.0 as usize].view_mut = ref_writable;
            if let Some(r) = root {
                self.fs().info[value.0 as usize].roots = if elem_roots.is_empty() { vec![r] } else { elem_roots };
            }
        }
        self.check_loop_tactics(&tactics, span, false);
        self.fs().loops += 1;
        let b = self.check_block_in_scope(body);
        self.fs().loops -= 1;
        let mut locals = self.pop_scope();
        locals.extend(b.locals.iter().copied());
        let body = Block { stmts: b.stmts, locals: b.locals, span: b.span };
        let _ = locals;
        self.stmt(StmtKind::Each { index, value, by_ref: binding.by_ref, iter: kind, body, tactics }, span)
    }

    fn find_iterator(&mut self, it: &Expr) -> Option<(FuncId, Vec<GArg>, TyId)> {
        let iface = self.p.lang.iterator?;
        let (imp, subst) = super::super::collect::find_impl(self.p, iface, it.ty)?;
        let next = self.p.impls[imp.0 as usize].methods.get("next").copied()?;
        let ret = self.p.funcs[next.0 as usize].ret;
        let ret = self.p.types.subst(ret, &subst);
        let TyKind::Optional(el) = self.p.types.kind(ret).clone() else { return None };
        let gargs = self.p.method_gargs(next, it.ty);
        Some((next, gargs, el))
    }

    fn check_loop_tactics(&mut self, tactics: &[TacticKind], span: Span, is_while: bool) {
        for t in tactics {
            if *t == TacticKind::Parallel {
                self.err("V0606", span, "`parallel` applies to regions, not to individual loops", "not supported here")
                    .help("wrap the loop in `region name [ ... ] by parallel`");
            }
            if is_while && *t == TacticKind::Simd {
                self.warn("V0607", span, "`simd` on a `while` loop is only a hint; vectorizers rarely handle unknown trip counts", "hint");
            }
        }
    }

    fn check_claim(&mut self, mutable: bool, targets: &[ast::Expr], body: &ast::Block, span: Span) -> Option<Stmt> {
        self.push_scope();
        let depth = self.depth();
        let mut pushed = 0;
        for t in targets {
            let e = self.check_expr(t, None);
            if e.ty == ERROR {
                continue;
            }
            let Some(root) = place_root(&e) else {
                self.err("V0314", t.span, "`claim` needs a variable, parameter or field", "not claimable");
                continue;
            };
            let local = self.local(root).clone();
            if mutable {
                if local.is_ref && !self.fsr().info[root.0 as usize].view_mut {
                    self.err("V0308", t.span, format!("`{}` is a read-only reference and cannot be claimed mutably", local.name), "read-only");
                }
                self.check_not_borrowed(root, t.span, "claim mutably");
            } else {
                self.check_not_mut_borrowed(root, t.span);
                self.add_borrow(root, false, t.span, depth, "claimed read-only");
            }
            self.fs().claims.push(ClaimEntry { root, mutable });
            pushed += 1;
        }
        let b = self.check_block_in_scope(body);
        for _ in 0..pushed {
            self.fs().claims.pop();
        }
        self.pop_scope();
        self.stmt(StmtKind::Claim(b), span)
    }

    fn check_region(&mut self, name: &ast::Ident, body: &ast::Block, output: Option<&ast::Ident>, tactics: &[ast::Tactic], span: Span) -> Option<Stmt> {
        let file = self.file();
        let tactics = Collector::new(self.p, self.diags).tactics(tactics, file, super::super::collect::TacticSite::Region);
        let saved_loops = self.fsr().loops;
        self.fs().loops = 0;
        self.fs().regions += 1;
        self.fs().value_blocks.push(ValueBlock { ty: None });
        let outer_depth = self.depth();
        let parallel = tactics.contains(&TacticKind::Parallel);
        let saved_parallel = self.fsr().parallel_scope;
        if parallel {
            self.fs().parallel_scope = Some(outer_depth + 1);
        }
        let region_scope = outer_depth + 1;
        self.fs().saved_loops.push(region_scope as u32);
        let b = self.check_block_in_scope(body);
        self.fs().saved_loops.pop();
        self.fs().parallel_scope = saved_parallel;
        let vb = self.fs().value_blocks.pop().unwrap();
        self.fs().regions -= 1;
        self.fs().loops = saved_loops;
        let yields = block_yields(&b);
        let output_local = match (output, vb.ty) {
            (Some(o), Some(ty)) => Some(self.declare_local(&o.name, ty, o.span, None)),
            (Some(o), None) => {
                self.err("V0608", o.span, format!("region `{}` names an output but never yields a value", name.name), "no `yield`")
                    .help("produce the output with `yield value` at the end of the region");
                None
            }
            (None, Some(_)) if yields => {
                self.err("V0608", name.span, format!("region `{}` yields a value but does not name its output", name.name), "unnamed output")
                    .help(format!("write `region {} [ ... ] -> result`", name.name));
                None
            }
            _ => None,
        };
        if output_local.is_some() && !region_always_yields(&b) {
            self.err("V0608", name.span, format!("region `{}` can finish without yielding its output", name.name), "missing `yield`");
        }
        // Tactic validation.
        let mut reduction = None;
        let has_loop = contains_loop(&b);
        for t in &tactics {
            match t {
                TacticKind::Simd | TacticKind::Unroll(_) if !has_loop => {
                    self.err("V0609", span, format!("tactic `{}` needs a loop in region `{}`", tactic_name(*t), name.name), "no loop to transform");
                }
                TacticKind::Reduce => match find_reduction(&b, output_local.is_some()) {
                    Ok(r) => reduction = Some(r),
                    Err(why) => {
                        self.err("V0610", span, format!("region `{}` is not a reduction: {why}", name.name), "`by reduce` cannot apply")
                            .help("a reduction declares an accumulator, updates it in one `each` loop with `+=`, `*=`, `&=`, `|=`, `^=` or `math.min`/`math.max`, and yields it");
                    }
                },
                TacticKind::Parallel => {
                    if self.p.target.freestanding {
                        self.err("V0701", span, "`parallel` needs threads, which freestanding builds do not have", "no threads");
                    }
                    let accumulator = if tactics.contains(&TacticKind::Reduce) { find_reduction(&b, output_local.is_some()).ok().map(|r| r.0) } else { None };
                    let shape = check_parallel_shape(&b).and_then(|()| match outer_write(&b, accumulator) {
                        Some((l, how)) => {
                            let n = self.local(l).name.clone();
                            Err(if how {
                                format!("iterations write `{n}`, which is declared outside the loop")
                            } else {
                                format!("iterations pass `{n}`, which is declared outside the loop, as `mut`")
                            })
                        }
                        None => Ok(()),
                    });
                    if let Err(why) = shape {
                        let d = self.err("V0611", span, format!("region `{}` cannot run in parallel: {why}", name.name), "`by parallel` rejected")
                            .help("a parallel region is one `each` loop whose iterations only write their own element (`each ref`) or variables declared inside the loop");
                        if accumulator.is_none() {
                            d.help.push("to combine a value across iterations, make the region a reduction: `by [parallel, reduce]`".into());
                        }
                    }
                }
                TacticKind::Fuse => {
                    self.warn("V0612", span, "`fuse` is not implemented in Vanta 0.2 and has no effect", "ignored tactic").help("the region runs as written");
                }
                _ => {}
            }
        }
        if let Some(rl) = &reduction {
            let _ = rl;
        }
        self.stmt(StmtKind::Region { name: name.name.clone(), body: b, output: output_local, tactics, reduction }, span)
    }

    // ----- patterns and match ------------------------------------------------

    pub fn check_pattern(&mut self, pat: &ast::Pattern, ty: TyId, _in_is: bool) -> Pattern {
        let ty_stripped = self.p.strip_ref(ty);
        let kind = self.p.types.kind(ty_stripped).clone();
        let span = pat.span;
        match &pat.kind {
            PatternKind::Wildcard => Pattern::Wildcard,
            PatternKind::Literal(e) => {
                let v = self.check_expr(e, Some(ty_stripped));
                let v = self.coerce(v, ty_stripped, e.span);
                match v.kind {
                    ExprKind::Int(i) => Pattern::Int(i),
                    ExprKind::Bool(b) => Pattern::Bool(b),
                    ExprKind::Char(c) => Pattern::Char(c),
                    ExprKind::Str(s) => Pattern::Str(s),
                    ExprKind::Float(f) => Pattern::Float(f),
                    _ => Pattern::Wildcard,
                }
            }
            PatternKind::Range { lo, hi, inclusive } => {
                let l = self.check_expr(lo, Some(ty_stripped));
                let l = self.coerce(l, ty_stripped, lo.span);
                let h = self.check_expr(hi, Some(ty_stripped));
                let h = self.coerce(h, ty_stripped, hi.span);
                let val = |e: &Expr| match e.kind {
                    ExprKind::Int(i) => Some(i),
                    ExprKind::Char(c) => Some(c as i128),
                    _ => None,
                };
                match (val(&l), val(&h)) {
                    (Some(a), Some(b)) => {
                        if a > b || (a == b && !inclusive) {
                            self.err("V0246", span, "this range pattern matches nothing", "empty range");
                        }
                        Pattern::Range { lo: a, hi: b, inclusive: *inclusive }
                    }
                    _ => {
                        if ty_stripped != ERROR {
                            self.err("V0246", span, "range patterns need integer or character bounds", "invalid range");
                        }
                        Pattern::Wildcard
                    }
                }
            }
            PatternKind::Name(path) => {
                let last = &path[path.len() - 1];
                if last.name == "none" && path.len() == 1 {
                    if !matches!(kind, TyKind::Optional(_)) && ty_stripped != ERROR {
                        let tn = self.ty_name(ty);
                        self.err("V0247", span, format!("`none` matches optional values, but this value is `{tn}`"), "not optional");
                    }
                    return Pattern::None;
                }
                if let TyKind::Adt(a, _) = &kind {
                    let def = self.p.adts[a.0 as usize].clone();
                    if let Some(vi) = def.variants.iter().position(|v| v.name == last.name) {
                        if !def.variants[vi].fields.is_empty() {
                            let n = def.variants[vi].fields.len();
                            self.err(
                                "V0248",
                                span,
                                format!("variant `{}` has {n} field(s); match them: `{}({})`", last.name, last.name, vec!["_"; n].join(", ")),
                                "missing fields",
                            );
                        }
                        return Pattern::Variant { variant: vi as u32, fields: Vec::new() };
                    }
                    if path.len() > 1 {
                        self.err("V0249", span, format!("`{}` has no variant `{}`", def.name, last.name), "unknown variant");
                        return Pattern::Wildcard;
                    }
                }
                if path.len() > 1 {
                    self.err("V0249", span, "expected a variant name", "not a variant");
                    return Pattern::Wildcard;
                }
                // A binding. Values that own resources are bound by reference,
                // unless the arm takes ownership of a temporary's payload.
                let by_ref = self.p.needs_drop(ty_stripped) && !self.fsr().owned_binding;
                let lty = if by_ref { self.p.types.reference(ty_stripped) } else { ty_stripped };
                let l = self.declare_local(&last.name, lty, last.span, None);
                if by_ref {
                    self.fs().locals[l.0 as usize].is_ref = true;
                }
                Pattern::Bind(l)
            }
            PatternKind::Variant(path, subs) => {
                let last = &path[path.len() - 1];
                match (&kind, last.name.as_str()) {
                    (TyKind::Optional(inner), "some") if path.len() == 1 => {
                        if subs.len() != 1 {
                            self.err("V0248", span, "`some` takes one pattern", "wrong number of patterns");
                            return Pattern::Wildcard;
                        }
                        Pattern::Some(Box::new(self.check_pattern(&subs[0], *inner, _in_is)))
                    }
                    (TyKind::Result(ok, _), "ok") if path.len() == 1 => {
                        if subs.len() != 1 {
                            self.err("V0248", span, "`ok` takes one pattern", "wrong number of patterns");
                            return Pattern::Wildcard;
                        }
                        Pattern::Ok(Box::new(self.check_pattern(&subs[0], *ok, _in_is)))
                    }
                    (TyKind::Result(_, err), "err") if path.len() == 1 => {
                        if subs.len() != 1 {
                            self.err("V0248", span, "`err` takes one pattern", "wrong number of patterns");
                            return Pattern::Wildcard;
                        }
                        Pattern::Err(Box::new(self.check_pattern(&subs[0], *err, _in_is)))
                    }
                    (TyKind::Adt(a, _), name) => {
                        let def = self.p.adts[a.0 as usize].clone();
                        let Some(vi) = def.variants.iter().position(|v| v.name == name) else {
                            let candidates: Vec<String> = def.variants.iter().map(|v| v.name.clone()).collect();
                            let hint = crate::diag::suggest(name, candidates.iter().map(|s| s.as_str())).map(|s| s.to_string());
                            let d = self.err("V0249", last.span, format!("`{}` has no variant `{name}`", def.name), "unknown variant");
                            if let Some(h) = hint {
                                d.help.push(format!("did you mean `{h}`?"));
                            }
                            return Pattern::Wildcard;
                        };
                        let v = def.variants[vi].clone();
                        if v.fields.len() != subs.len() {
                            self.err(
                                "V0248",
                                span,
                                format!("variant `{name}` has {} field(s), the pattern has {}", v.fields.len(), subs.len()),
                                "wrong number of patterns",
                            );
                            return Pattern::Wildcard;
                        }
                        let (_, subst) = self.p.adt_subst(ty_stripped).unwrap();
                        let mut fields = Vec::new();
                        for (sp, (_, fty)) in subs.iter().zip(&v.fields) {
                            let fty = self.p.types.subst(*fty, &subst);
                            fields.push(self.check_pattern(sp, fty, _in_is));
                        }
                        Pattern::Variant { variant: vi as u32, fields }
                    }
                    (TyKind::Error, _) => Pattern::Wildcard,
                    _ => {
                        let tn = self.ty_name(ty);
                        self.err("V0249", span, format!("pattern `{}(...)` does not match a value of type `{tn}`", last.name), "wrong pattern");
                        Pattern::Wildcard
                    }
                }
            }
        }
    }

    pub fn check_match(&mut self, scrut: &ast::Expr, arms: &[ast::MatchArm], span: Span, expected: Option<TyId>, as_stmt: bool) -> Expr {
        let s = self.check_expr(scrut, None);
        let s = self.default_literal(s);
        let s = self.auto_deref(s);
        let mut result_ty = if as_stmt { None } else { expected };
        let mut out = Vec::new();
        // Matching a temporary that owns memory (a call result): `some(v)`,
        // `ok(v)` and `err(e)` move the payload into the binding, since nothing
        // else can use the temporary afterwards.
        let scrut_is_temp = !super::expr::is_place(&s) && self.p.needs_drop(s.ty);
        for arm in arms {
            self.push_scope();
            let owned = scrut_is_temp && arm.guard.is_none() && arm.patterns.len() == 1 && binds_whole_payload(&arm.patterns[0]);
            self.fs().owned_binding = owned;
            let patterns: Vec<Pattern> = arm.patterns.iter().map(|p| self.check_pattern(p, s.ty, false)).collect();
            self.fs().owned_binding = false;
            for p in &patterns {
                self.bind_pattern_views(p, &s, arm.span);
            }
            if patterns.len() > 1 && patterns.iter().any(pattern_binds) {
                self.err("V0250", arm.span, "alternative patterns cannot bind names", "binding in `|` pattern");
            }
            let guard = arm.guard.as_ref().map(|g| {
                let e = self.check_expr(g, Some(BOOL));
                self.coerce(e, BOOL, g.span)
            });
            let body = match &arm.body {
                ast::ArmBody::Expr(e) => {
                    if as_stmt {
                        // A nested `match` in a statement arm is a statement too.
                        let v = if let ast::ExprKind::Match(inner, inner_arms) = &e.kind {
                            self.check_match(inner, inner_arms, e.span, None, true)
                        } else {
                            self.check_expr(e, None)
                        };
                        let v = self.default_literal(v);
                        let es = e.span;
                        Block { stmts: vec![Stmt { kind: StmtKind::Expr(v), span: es }], locals: Vec::new(), span: es }
                    } else {
                        let v = self.check_expr(e, result_ty);
                        let v = match result_ty {
                            Some(t) => self.coerce_owned(v, t, e.span),
                            None => {
                                if v.ty == NEVER {
                                    v
                                } else {
                                    let v = self.default_literal(v);
                                    result_ty = Some(v.ty);
                                    self.consume(v)
                                }
                            }
                        };
                        let es = e.span;
                        let kind = if v.ty == NEVER { StmtKind::Expr(v) } else { StmtKind::Yield(v) };
                        Block { stmts: vec![Stmt { kind, span: es }], locals: Vec::new(), span: es }
                    }
                }
                ast::ArmBody::Block(b) => {
                    if as_stmt {
                        self.check_block_in_scope(b)
                    } else {
                        self.fs().value_blocks.push(ValueBlock { ty: result_ty });
                        let block = self.check_block_in_scope(b);
                        let vb = self.fs().value_blocks.pop().unwrap();
                        if result_ty.is_none() {
                            result_ty = vb.ty;
                        }
                        if !region_always_yields(&block) && !block_diverges(&block) && !block_leaves(&block) {
                            self.err("V0251", b.span, "this arm must produce a value with `yield`", "no value").help("end the block with `yield value`");
                        }
                        block
                    }
                }
            };
            let mut locals = self.pop_scope();
            locals.extend(body.locals.iter().copied());
            out.push(Arm { patterns, guard, body: Block { locals, ..body }, span: arm.span });
        }
        self.check_exhaustive(&s, &out, arms, span);
        let ty = if as_stmt { VOID } else { result_ty.unwrap_or(VOID) };
        self.mk(ExprKind::Match(Box::new(s), out), ty, span)
    }

    fn check_exhaustive(&mut self, s: &Expr, arms: &[Arm], ast_arms: &[ast::MatchArm], span: Span) {
        let ty = self.p.strip_ref(s.ty);
        if ty == ERROR {
            return;
        }
        let mut covered_all = false;
        for (i, arm) in arms.iter().enumerate() {
            if covered_all {
                self.warn("V0005", ast_arms[i].span, "unreachable match arm", "an earlier arm matches everything");
                break;
            }
            if arm.guard.is_none() && arm.patterns.iter().any(irrefutable) {
                covered_all = true;
            }
        }
        if covered_all {
            return;
        }
        let unguarded: Vec<&Pattern> = arms.iter().filter(|a| a.guard.is_none()).flat_map(|a| a.patterns.iter()).collect();
        let missing: Vec<String> = match self.p.types.kind(ty).clone() {
            TyKind::Bool => {
                let t = unguarded.iter().any(|p| matches!(p, Pattern::Bool(true)));
                let f = unguarded.iter().any(|p| matches!(p, Pattern::Bool(false)));
                [(!t).then(|| "true".to_string()), (!f).then(|| "false".to_string())].into_iter().flatten().collect()
            }
            TyKind::Optional(_) => {
                let n = unguarded.iter().any(|p| matches!(p, Pattern::None));
                let s = unguarded.iter().any(|p| matches!(p, Pattern::Some(inner) if irrefutable(inner)));
                [(!n).then(|| "none".to_string()), (!s).then(|| "some(_)".to_string())].into_iter().flatten().collect()
            }
            TyKind::Result(..) => {
                let o = unguarded.iter().any(|p| matches!(p, Pattern::Ok(inner) if irrefutable(inner)));
                let e = unguarded.iter().any(|p| matches!(p, Pattern::Err(inner) if irrefutable(inner)));
                [(!o).then(|| "ok(_)".to_string()), (!e).then(|| "err(_)".to_string())].into_iter().flatten().collect()
            }
            TyKind::Adt(a, _) if matches!(self.p.adts[a.0 as usize].kind, AdtKind::Enum { .. }) => {
                let def = self.p.adts[a.0 as usize].clone();
                def.variants
                    .iter()
                    .enumerate()
                    .filter(|(vi, _)| {
                        !unguarded
                            .iter()
                            .any(|p| matches!(p, Pattern::Variant { variant, fields } if *variant as usize == *vi && fields.iter().all(irrefutable)))
                    })
                    .map(|(_, v)| if v.fields.is_empty() { v.name.clone() } else { format!("{}({})", v.name, vec!["_"; v.fields.len()].join(", ")) })
                    .collect()
            }
            _ => vec!["else".to_string()],
        };
        if !missing.is_empty() {
            let list = missing.iter().map(|m| format!("`{m}`")).collect::<Vec<_>>().join(", ");
            let msg = if missing == ["else"] { "match is not exhaustive".to_string() } else { format!("match is not exhaustive: missing {list}") };
            let help = if missing == ["else"] {
                "add an `else: ...` arm for the remaining values".to_string()
            } else {
                format!("add arms for {list}, or an `else: ...` arm")
            };
            self.err("V0252", span, msg, "not all values are handled").help(help);
        }
    }

    // ----- mutability and borrows ---------------------------------------------

    pub fn add_borrow(&mut self, root: LocalId, mutable: bool, span: Span, scope: usize, reason: &'static str) {
        self.fs().borrows.push(Borrow { root, mutable, span, scope, reason });
    }

    pub fn check_not_borrowed(&mut self, l: LocalId, span: Span, what: &str) {
        if let Some(b) = self.fsr().borrows.iter().rev().find(|b| b.root == l).cloned() {
            let name = self.local(l).name.clone();
            let file = self.file();
            self.err("V0309", span, format!("cannot {what} `{name}` while it is {}", b.reason), format!("`{name}` is in use"))
                .also(file, b.span, format!("{} here", b.reason))
                .help("finish using the borrow first; borrows end at the end of their block");
        }
    }

    fn check_not_mut_borrowed(&mut self, l: LocalId, span: Span) {
        if let Some(b) = self.fsr().borrows.iter().rev().find(|b| b.root == l && b.mutable).cloned() {
            let name = self.local(l).name.clone();
            let file = self.file();
            self.err("V0309", span, format!("`{name}` is already {}", b.reason), "conflicting access").also(file, b.span, "borrowed mutably here");
        }
    }

    /// Checks that the place may be written: owned variables, `mut` parameters,
    /// claimed parameters, or writable views.
    pub fn require_mutable(&mut self, place: &Expr, span: Span, what: &str) {
        if place.ty == ERROR {
            return;
        }
        if through_raw_pointer(place) {
            if self.fsr().unsafe_depth == 0 {
                self.err("V0803", span, "writing through a raw pointer requires `unsafe`", "raw pointer");
            }
            return;
        }
        let Some(root) = place_root(place) else { return };
        self.fs().info[root.0 as usize].changed = true;
        let local = self.local(root).clone();
        let info_mut = self.fsr().info[root.0 as usize].declared_mut;
        let view_mut = self.fsr().info[root.0 as usize].view_mut;
        let depth = self.fsr().info[root.0 as usize].depth;
        let claimed = self.fsr().claims.iter().any(|c| c.root == root && c.mutable);
        let name = local.name.clone();
        if let Some(scope) = self.fsr().parallel_scope {
            if depth < scope && !local.is_ref {
                self.err("V0611", span, format!("a parallel region cannot {what} `{name}`, which is shared by all iterations"), "data race")
                    .help("write only the iterated element (`each ref`) or variables declared inside the loop");
                return;
            }
        }
        if self.fsr().regions > 0 && !local.is_ref && !claimed && local.param.is_none() {
            let region_scope = self.fsr().saved_loops.last().copied().unwrap_or(0) as usize;
            if depth < region_scope && !self.p.is_view(local.ty) {
                self.err("V0613", span, format!("a region cannot {what} `{name}`, which is declared outside it"), "outside the region")
                    .help("produce results with `yield`, or `claim mut` the variable inside the region");
                return;
            }
        }
        if local.is_ref || (self.p.is_view(local.ty) && local.param.is_none() && !is_owned_root(place, root)) {
            if !view_mut {
                self.err("V0308", span, format!("cannot {what} `{name}`: it is a read-only view"), "read-only")
                    .help("create the view from a mutable place, or claim the original with `claim mut`");
            }
            return;
        }
        match local.param {
            Some(ParamMode::Borrow) => {
                let self_word = name == "self";
                let d = self.err(
                    "V0308",
                    span,
                    format!("cannot {what} {}`{name}`: parameters are read-only", if self_word { "" } else { "parameter " }),
                    "read-only parameter",
                );
                if self_word {
                    d.help.push("claim it for the change: `claim mut self [ ... ]`".into());
                } else {
                    d.help.push(format!("claim it for the change: `claim mut {name} [ ... ]`, or declare `mut {name}`"));
                }
            }
            Some(ParamMode::Mut) if !info_mut && !claimed => {
                self.err("V0308", span, format!("`{name}` can only be changed inside `claim mut {name} [ ... ]`"), "not claimed here");
            }
            None if self.fsr().info[root.0 as usize].immutable => {
                let file = self.file();
                self.err("V0308", span, format!("cannot {what} `{name}`: it was declared without `mut`"), "cannot change")
                    .also(file, local.span, "declared here")
                    .help(format!("declare it with `mut {name} = ...` if it changes"));
            }
            _ => {
                // Owned variable: frozen while borrowed.
                if let Some(b) = self.fsr().borrows.iter().rev().find(|b| b.root == root).cloned() {
                    if !claimed || !b.mutable {
                        let file = self.file();
                        self.err("V0309", span, format!("cannot {what} `{name}` while it is {}", b.reason), "borrowed").also(
                            file,
                            b.span,
                            format!("{} here", b.reason),
                        );
                    }
                }
            }
        }
    }

    pub fn check_parallel_capture(&mut self, _l: LocalId, _span: Span, _write: bool) {}

    /// Whether `e` may be written, without reporting anything.
    fn is_writable(&mut self, e: &Expr, span: Span) -> bool {
        let before = self.diags.list.len();
        self.require_mutable(e, span, "write");
        let ok = self.diags.list.len() == before;
        self.diags.list.truncate(before);
        ok
    }

    /// Views bound by a pattern borrow from the scrutinee, like `x = scrutinee`.
    pub fn bind_pattern_views(&mut self, pat: &Pattern, scrut: &Expr, span: Span) {
        let mut locals = Vec::new();
        pattern_locals(pat, &mut locals);
        for l in locals {
            self.bind_view(l, scrut, span);
        }
    }

    /// Records the provenance of a new view local and borrows its roots.
    pub fn bind_view(&mut self, l: LocalId, init: &Expr, span: Span) {
        let ty = self.local(l).ty;
        if !self.p.is_view(ty) && !matches!(self.p.types.kind(ty), TyKind::Task(_)) {
            return;
        }
        let roots = self.expr_roots(init);
        let depth = self.fsr().info[l.0 as usize].depth;
        let mut writable = true;
        for r in &roots {
            if *r == l {
                continue;
            }
            let rl = self.local(*r).clone();
            let rinfo_mut = self.fsr().info[r.0 as usize].declared_mut || self.fsr().info[r.0 as usize].view_mut;
            let claimed = self.fsr().claims.iter().any(|c| c.root == *r && c.mutable);
            let mutable_root = match rl.param {
                Some(ParamMode::Borrow) => false,
                Some(ParamMode::Mut) => rinfo_mut || claimed,
                Some(ParamMode::Own) => true,
                None => (!rl.is_ref && !self.fsr().info[r.0 as usize].immutable) || rinfo_mut,
            };
            // A view may change the original, so the original counts as changed.
            self.fs().info[r.0 as usize].changed = true;
            writable &= mutable_root;
            if rl.param.is_none() {
                self.add_borrow(*r, false, span, depth, "borrowed by a view");
            }
        }
        let info = &mut self.fs().info[l.0 as usize];
        info.roots = roots;
        info.view_mut = writable;
    }

    fn rebind_view(&mut self, l: LocalId, value: &Expr, span: Span) {
        let roots = self.expr_roots(value);
        let target_depth = self.fsr().info[l.0 as usize].depth;
        for r in &roots {
            let rd = self.fsr().info[r.0 as usize].depth;
            if rd > target_depth && self.local(*r).param.is_none() {
                let (rn, ln) = (self.local(*r).name.clone(), self.local(l).name.clone());
                self.err("V0302", span, format!("`{rn}` does not live long enough to be viewed by `{ln}`"), format!("`{rn}` is dropped before `{ln}`"))
                    .help("declare the viewed value in the same block as the view, or copy the data");
                return;
            }
            if self.local(*r).param.is_none() {
                self.add_borrow(*r, false, span, target_depth, "borrowed by a view");
            }
        }
        let info = &mut self.fs().info[l.0 as usize];
        for r in roots {
            if !info.roots.contains(&r) {
                info.roots.push(r);
            }
        }
    }

    /// Locals whose memory a value may refer to. Empty means static or owned data.
    pub fn expr_roots(&self, e: &Expr) -> Vec<LocalId> {
        let mut out = Vec::new();
        self.roots_into(e, &mut out);
        out
    }

    fn roots_into(&self, e: &Expr, out: &mut Vec<LocalId>) {
        let push = |out: &mut Vec<LocalId>, l: LocalId| {
            if !out.contains(&l) {
                out.push(l);
            }
        };
        match &e.kind {
            ExprKind::Local(l) | ExprKind::Move(l) => {
                let local = self.local(*l);
                let info = &self.fsr().info[l.0 as usize];
                if (local.is_ref || self.p.is_view(local.ty) || matches!(self.p.types.kind(local.ty), TyKind::Task(_))) && local.param.is_none() {
                    for r in &info.roots {
                        push(out, *r);
                    }
                } else if !self.p.types.is_numeric(local.ty) && local.ty != BOOL && local.ty != CHAR && !matches!(self.p.types.kind(local.ty), TyKind::Ptr(_)) {
                    // A raw pointer owns nothing: a view made from it (in `unsafe`) is not tied to the pointer variable.
                    push(out, *l);
                }
            }
            ExprKind::Field(b, _)
            | ExprKind::Component(b, _)
            | ExprKind::Index(b, _)
            | ExprKind::Deref(b)
            | ExprKind::RefOf(b)
            | ExprKind::ArrayToSpan(b)
            | ExprKind::VariantField(b, _, _)
            | ExprKind::StrIndex(b, _)
            | ExprKind::Cast(b, _)
            | ExprKind::WrapSome(b)
            | ExprKind::WrapOk(b) => self.roots_into(b, out),
            ExprKind::Slice { base, .. } => self.roots_into(base, out),
            ExprKind::Call { args, .. }
            | ExprKind::CallIface { args, .. }
            | ExprKind::CallDyn { args, .. }
            | ExprKind::Spawn { args, .. }
            | ExprKind::Builtin(_, args)
            | ExprKind::Variant { fields: args, .. }
            | ExprKind::Array(args) => {
                for a in args {
                    if !self.p.types.is_numeric(a.ty) && a.ty != BOOL && a.ty != CHAR {
                        self.roots_into(a, out);
                    }
                }
            }
            ExprKind::Struct { fields, components, .. } => {
                for a in fields.iter().chain(components) {
                    self.roots_into(a, out);
                }
            }
            ExprKind::Coalesce(a, b) => {
                self.roots_into(a, out);
                self.roots_into(b, out);
            }
            ExprKind::Match(s, arms) => {
                self.roots_into(s, out);
                for arm in arms {
                    for st in &arm.body.stmts {
                        if let StmtKind::Yield(v) = &st.kind {
                            self.roots_into(v, out);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// A returned view must refer to memory the caller owns (borrowed parameters or static data).
    pub fn check_return_view(&mut self, e: &Expr, span: Span) {
        if !self.p.is_view(e.ty) {
            return;
        }
        for r in self.expr_roots(e) {
            let local = self.local(r).clone();
            match local.param {
                Some(ParamMode::Borrow) | Some(ParamMode::Mut) => {}
                _ => {
                    let what = if local.param == Some(ParamMode::Own) { "owned parameter" } else { "local variable" };
                    self.err("V0302", span, format!("returns a view of {what} `{}`, which is dropped when the function returns", local.name), "would dangle")
                        .help("return an owned value (such as `String`) instead, or view data passed in by the caller");
                    return;
                }
            }
        }
    }
}

fn is_owned_root(place: &Expr, _root: LocalId) -> bool {
    matches!(place.kind, ExprKind::Local(_))
}

fn through_raw_pointer(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::PtrIndex(..) => true,
        ExprKind::Deref(b) => matches!(b.ty, _) && matches!(&b.kind, _ if false) || is_ptr_deref(e),
        ExprKind::Field(b, _) | ExprKind::Component(b, _) | ExprKind::Index(b, _) => through_raw_pointer(b),
        _ => false,
    }
}

fn is_ptr_deref(_e: &Expr) -> bool {
    false
}

fn pattern_locals(p: &Pattern, out: &mut Vec<LocalId>) {
    match p {
        Pattern::Bind(l) => out.push(*l),
        Pattern::Some(i) | Pattern::Ok(i) | Pattern::Err(i) => pattern_locals(i, out),
        Pattern::Variant { fields, .. } => fields.iter().for_each(|f| pattern_locals(f, out)),
        _ => {}
    }
}

fn pattern_binds(p: &Pattern) -> bool {
    match p {
        Pattern::Bind(_) => true,
        Pattern::Some(i) | Pattern::Ok(i) | Pattern::Err(i) => pattern_binds(i),
        Pattern::Variant { fields, .. } => fields.iter().any(pattern_binds),
        _ => false,
    }
}

fn irrefutable(p: &Pattern) -> bool {
    matches!(p, Pattern::Wildcard | Pattern::Bind(_))
}

fn tactic_name(t: TacticKind) -> &'static str {
    match t {
        TacticKind::Inline => "inline",
        TacticKind::NoInline => "noinline",
        TacticKind::Hot => "hot",
        TacticKind::Cold => "cold",
        TacticKind::Simd => "simd",
        TacticKind::Parallel => "parallel",
        TacticKind::Reduce => "reduce",
        TacticKind::Unroll(_) => "unroll",
        TacticKind::Fuse => "fuse",
    }
}

fn block_yields(b: &Block) -> bool {
    let mut found = false;
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Yield(_) => found = true,
            StmtKind::When(_, t, e) => found |= block_yields(t) || e.as_ref().is_some_and(block_yields),
            StmtKind::Block(x) | StmtKind::Claim(x) | StmtKind::Unsafe(x) => found |= block_yields(x),
            StmtKind::Each { body, .. } | StmtKind::While(_, body, _) => found |= block_yields(body),
            _ => {}
        }
    }
    found
}

/// Every path through the block reaches a `yield` (or diverges).
pub fn region_always_yields(b: &Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::Yield(_) => true,
        StmtKind::When(_, t, Some(e)) => region_always_yields(t) && region_always_yields(e),
        StmtKind::Block(x) | StmtKind::Claim(x) | StmtKind::Unsafe(x) => region_always_yields(x),
        _ => stmt_diverges(s),
    })
}

fn contains_loop(b: &Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::Each { .. } | StmtKind::While(..) => true,
        StmtKind::When(_, t, e) => contains_loop(t) || e.as_ref().is_some_and(contains_loop),
        StmtKind::Block(x) | StmtKind::Claim(x) | StmtKind::Unsafe(x) => contains_loop(x),
        _ => false,
    })
}

/// Recognizes `acc = init; each x in xs [ acc op= f(x) ]; yield acc`.
/// Looks for accumulator updates in a reduction loop body, including inside
/// `when` branches and plain blocks (conditional updates are still associative).
fn scan_reduction(stmts: &[Stmt], acc: LocalId, op: &mut Option<ReduceOp>, uses_elsewhere: &mut bool) -> Result<(), String> {
    for s in stmts {
        match &s.kind {
            StmtKind::OpAssign(bop, place, value) if matches!(place.kind, ExprKind::Local(l) if l == acc) => {
                let this = match bop {
                    BinOp::Add => ReduceOp::Add,
                    BinOp::Mul => ReduceOp::Mul,
                    BinOp::BitAnd => ReduceOp::And,
                    BinOp::BitOr => ReduceOp::Or,
                    BinOp::BitXor => ReduceOp::Xor,
                    _ => return Err(format!("`{}=` is not an associative reduction operator", bop.symbol())),
                };
                if op.is_some_and(|o| o != this) {
                    return Err("the accumulator is updated with different operators".into());
                }
                *op = Some(this);
                if mentions_local(value, acc) {
                    *uses_elsewhere = true;
                }
            }
            StmtKind::When(cond, then, otherwise) => {
                if mentions_local(cond, acc) {
                    *uses_elsewhere = true;
                }
                scan_reduction(&then.stmts, acc, op, uses_elsewhere)?;
                if let Some(e) = otherwise {
                    scan_reduction(&e.stmts, acc, op, uses_elsewhere)?;
                }
            }
            StmtKind::Block(b) => scan_reduction(&b.stmts, acc, op, uses_elsewhere)?,
            _ => {
                let mut mentioned = false;
                visit_stmt(s, &mut |e| {
                    if matches!(e.kind, ExprKind::Local(l) if l == acc) {
                        mentioned = true;
                    }
                });
                if mentioned {
                    *uses_elsewhere = true;
                }
            }
        }
    }
    Ok(())
}

fn find_reduction(b: &Block, has_output: bool) -> Result<(LocalId, ReduceOp), String> {
    if !has_output {
        return Err("it does not yield an output".into());
    }
    let Some(StmtKind::Yield(y)) = b.stmts.last().map(|s| &s.kind) else {
        return Err("the region must end with `yield accumulator`".into());
    };
    let ExprKind::Local(acc) = y.kind else {
        return Err("the yielded value must be the accumulator variable".into());
    };
    let declared = b.stmts.iter().any(|s| matches!(&s.kind, StmtKind::Let(l, _) if *l == acc));
    if !declared {
        return Err("the accumulator must be declared inside the region".into());
    }
    let loops: Vec<&Stmt> = b.stmts.iter().filter(|s| matches!(s.kind, StmtKind::Each { .. })).collect();
    if loops.len() != 1 {
        return Err("it must contain exactly one `each` loop".into());
    }
    let StmtKind::Each { body, .. } = &loops[0].kind else { unreachable!() };
    let mut op = None;
    let mut uses_elsewhere = false;
    scan_reduction(&body.stmts, acc, &mut op, &mut uses_elsewhere)?;
    if uses_elsewhere {
        return Err("the accumulator is read inside the loop".into());
    }
    match op {
        Some(op) => Ok((acc, op)),
        None => Err("the loop never updates the accumulator".into()),
    }
}

fn mentions_local(e: &Expr, l: LocalId) -> bool {
    let mut found = false;
    visit_expr(e, &mut |x| {
        if matches!(x.kind, ExprKind::Local(y) | ExprKind::Move(y) if y == l) {
            found = true;
        }
    });
    found
}

/// A parallel region is a single `each` loop (plus local setup).
fn check_parallel_shape(b: &Block) -> Result<(), String> {
    let loops: Vec<&Stmt> = b.stmts.iter().filter(|s| matches!(s.kind, StmtKind::Each { .. })).collect();
    if loops.len() != 1 {
        return Err("it must contain exactly one `each` loop".into());
    }
    let StmtKind::Each { iter, body, .. } = &loops[0].kind else { unreachable!() };
    if matches!(iter, IterKind::Iterator { .. } | IterKind::Chars(_)) {
        return Err("only ranges, arrays and spans can be split across threads".into());
    }
    let mut problem = None;
    check_parallel_body(body, &mut problem);
    match problem {
        Some(p) => Err(p),
        None => Ok(()),
    }
}

/// The first variable declared outside the region's loop that an iteration
/// writes (`true`) or passes as `mut` (`false`). The reduction accumulator is
/// allowed: each thread gets its own copy.
fn outer_write(b: &Block, accumulator: Option<LocalId>) -> Option<(LocalId, bool)> {
    let Some(Stmt { kind: StmtKind::Each { index, value, body, .. }, .. }) = b.stmts.iter().find(|s| matches!(s.kind, StmtKind::Each { .. })) else {
        return None;
    };
    let mut inner: HashSet<LocalId> = HashSet::new();
    inner.insert(*value);
    inner.extend(index.iter().copied());
    declared_in(body, &mut inner);
    let outer = |l: LocalId| !inner.contains(&l) && Some(l) != accumulator;
    let mut found = None;
    writes_in(body, &mut |place, assign| {
        if found.is_none()
            && let Some(l) = place_root(place)
            && outer(l)
        {
            found = Some((l, assign));
        }
    });
    found
}

fn declared_in(b: &Block, out: &mut HashSet<LocalId>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let(l, _) => {
                out.insert(*l);
            }
            StmtKind::Each { index, value, body, .. } => {
                out.insert(*value);
                out.extend(index.iter().copied());
                declared_in(body, out);
            }
            StmtKind::When(_, t, e) => {
                declared_in(t, out);
                if let Some(e) = e {
                    declared_in(e, out);
                }
            }
            StmtKind::While(_, x, _) | StmtKind::Block(x) | StmtKind::Claim(x) | StmtKind::Unsafe(x) | StmtKind::Defer(x) => declared_in(x, out),
            StmtKind::Region { body, .. } => declared_in(body, out),
            _ => {}
        }
    }
    out.extend(b.locals.iter().copied());
}

/// Calls `f(place, true)` for every assignment target and `f(place, false)`
/// for every place borrowed with `RefOf` (`mut` arguments, `ref x`).
fn writes_in(b: &Block, f: &mut dyn FnMut(&Expr, bool)) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Assign(p, _) | StmtKind::OpAssign(_, p, _) => f(p, true),
            StmtKind::When(_, t, e) => {
                writes_in(t, f);
                if let Some(e) = e {
                    writes_in(e, f);
                }
            }
            StmtKind::While(_, x, _) | StmtKind::Block(x) | StmtKind::Claim(x) | StmtKind::Unsafe(x) | StmtKind::Defer(x) => writes_in(x, f),
            StmtKind::Each { body, .. } | StmtKind::Region { body, .. } => writes_in(body, f),
            _ => {}
        }
        visit_stmt(s, &mut |e| {
            if let ExprKind::RefOf(p) = &e.kind {
                f(p, false);
            }
        });
    }
}

fn check_parallel_body(b: &Block, problem: &mut Option<String>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Break | StmtKind::Continue if problem.is_none() => *problem = Some("iterations cannot `break` or `continue` across threads".into()),
            StmtKind::Unsafe(_) if problem.is_none() => *problem = Some("`unsafe` code cannot be proven race-free".into()),
            StmtKind::Defer(_) if problem.is_none() => *problem = Some("`defer` is not allowed in a parallel loop body".into()),
            StmtKind::When(_, t, e) => {
                check_parallel_body(t, problem);
                if let Some(e) = e {
                    check_parallel_body(e, problem);
                }
            }
            StmtKind::Block(x) | StmtKind::Claim(x) => check_parallel_body(x, problem),
            StmtKind::Each { body, .. } | StmtKind::While(_, body, _) => check_parallel_body(body, problem),
            _ => {}
        }
        visit_stmt(s, &mut |e| {
            if problem.is_none() {
                match &e.kind {
                    ExprKind::Spawn { .. } => *problem = Some("tasks cannot be spawned from a parallel loop".into()),
                    ExprKind::CallPtr(..) | ExprKind::CallDyn { .. } => *problem = Some("indirect calls cannot be checked for side effects".into()),
                    ExprKind::StrConcat(..) => {}
                    _ => {}
                }
            }
        });
    }
}

/// Collects the indices of fields of `self` assigned anywhere in the block.
pub fn collect_assigned_fields(b: &Block, self_l: LocalId, out: &mut HashSet<u32>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Assign(place, _) => {
                if let ExprKind::Field(base, i) = &place.kind {
                    if matches!(base.kind, ExprKind::Local(l) if l == self_l) {
                        out.insert(*i);
                    }
                }
            }
            StmtKind::When(_, t, e) => {
                collect_assigned_fields(t, self_l, out);
                if let Some(e) = e {
                    collect_assigned_fields(e, self_l, out);
                }
            }
            StmtKind::Block(x) | StmtKind::Claim(x) | StmtKind::Unsafe(x) => collect_assigned_fields(x, self_l, out),
            _ => {}
        }
    }
}

/// Calls `f` on every block directly inside `s`: statement bodies and blocks
/// inside its expressions (`match` arms, value blocks), not deeper.
fn nested_blocks_mut(s: &mut Stmt, f: &mut dyn FnMut(&mut Block)) {
    let ex = |e: &mut Expr, f: &mut dyn FnMut(&mut Block)| expr_blocks_mut(e, f);
    match &mut s.kind {
        StmtKind::Let(_, Some(e)) | StmtKind::Expr(e) | StmtKind::Return(Some(e)) | StmtKind::Yield(e) | StmtKind::Fail(e) | StmtKind::Contract(e, _) => {
            ex(e, f)
        }
        StmtKind::Assign(a, b) | StmtKind::OpAssign(_, a, b) => {
            ex(a, f);
            ex(b, f);
        }
        StmtKind::Assert(c, m, _) => {
            ex(c, f);
            if let Some(m) = m {
                ex(m, f);
            }
        }
        StmtKind::When(c, t, e) => {
            ex(c, f);
            f(t);
            if let Some(e) = e {
                f(e);
            }
        }
        StmtKind::While(c, b, _) => {
            ex(c, f);
            f(b);
        }
        StmtKind::Each { iter, body, .. } => {
            match iter {
                IterKind::Range { lo, hi, .. } => {
                    ex(lo, f);
                    ex(hi, f);
                }
                IterKind::Span(e) | IterKind::Chars(e) | IterKind::Iterator { value: e, .. } => ex(e, f),
            }
            f(body);
        }
        StmtKind::Block(b) | StmtKind::Claim(b) | StmtKind::Unsafe(b) | StmtKind::Defer(b) | StmtKind::Region { body: b, .. } => f(b),
        _ => {}
    }
}

/// Calls `f` on the outermost blocks inside an expression.
fn expr_blocks_mut(e: &mut Expr, f: &mut dyn FnMut(&mut Block)) {
    match &mut e.kind {
        ExprKind::Block(b) => f(b),
        ExprKind::Match(scrutinee, arms) => {
            expr_blocks_mut(scrutinee, f);
            for a in arms {
                if let Some(g) = &mut a.guard {
                    expr_blocks_mut(g, f);
                }
                f(&mut a.body);
            }
        }
        ExprKind::Field(b, _)
        | ExprKind::Component(b, _)
        | ExprKind::VariantField(b, _, _)
        | ExprKind::Deref(b)
        | ExprKind::RefOf(b)
        | ExprKind::ArrayToSpan(b)
        | ExprKind::Unary(_, b)
        | ExprKind::Cast(b, _)
        | ExprKind::Widen(b)
        | ExprKind::WrapSome(b)
        | ExprKind::WrapOk(b)
        | ExprKind::WrapErr(b)
        | ExprKind::ArrayRepeat(b, _)
        | ExprKind::Is(b, _)
        | ExprKind::Try(b)
        | ExprKind::Await(b)
        | ExprKind::ToDyn(b, _, _) => expr_blocks_mut(b, f),
        ExprKind::Index(a, b)
        | ExprKind::PtrIndex(a, b)
        | ExprKind::StrIndex(a, b)
        | ExprKind::Binary(_, a, b)
        | ExprKind::Coalesce(a, b)
        | ExprKind::StrConcat(a, b) => {
            expr_blocks_mut(a, f);
            expr_blocks_mut(b, f);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            expr_blocks_mut(base, f);
            if let Some(x) = lo {
                expr_blocks_mut(x, f);
            }
            if let Some(x) = hi {
                expr_blocks_mut(x, f);
            }
        }
        ExprKind::CallPtr(callee, args) => {
            expr_blocks_mut(callee, f);
            for a in args {
                expr_blocks_mut(a, f);
            }
        }
        ExprKind::Call { args, .. }
        | ExprKind::CallIface { args, .. }
        | ExprKind::CallDyn { args, .. }
        | ExprKind::Builtin(_, args)
        | ExprKind::Spawn { args, .. }
        | ExprKind::Array(args)
        | ExprKind::Variant { fields: args, .. } => {
            for a in args {
                expr_blocks_mut(a, f);
            }
        }
        ExprKind::Struct { fields, components, .. } => {
            for a in fields.iter_mut().chain(components.iter_mut()) {
                expr_blocks_mut(a, f);
            }
        }
        _ => {}
    }
}

fn ensure_stmts(checks: &[(Expr, String, Span)]) -> impl Iterator<Item = Stmt> + '_ {
    checks.iter().map(|(c, text, span)| Stmt { kind: StmtKind::Contract(c.clone(), text.clone()), span: *span })
}

/// `return v` becomes `result = v; <ensure checks>; return result`, at any
/// depth (including `match` arms and value blocks).
pub fn rewrite_returns_for_ensure(b: &mut Block, result: LocalId, checks: &[(Expr, String, Span)], enabled: bool) {
    let mut out = Vec::with_capacity(b.stmts.len());
    for mut s in std::mem::take(&mut b.stmts) {
        nested_blocks_mut(&mut s, &mut |inner| rewrite_returns_for_ensure(inner, result, checks, enabled));
        if let StmtKind::Return(Some(v)) = &mut s.kind {
            let ty = v.ty;
            let rspan = s.span;
            let v = std::mem::replace(v, Expr { kind: ExprKind::Void, ty, span: rspan });
            out.push(Stmt { kind: StmtKind::Assign(Expr { kind: ExprKind::Local(result), ty, span: rspan }, v), span: rspan });
            if enabled {
                out.extend(ensure_stmts(checks));
            }
            out.push(Stmt { kind: StmtKind::Return(Some(Expr { kind: ExprKind::Move(result), ty, span: rspan })), span: rspan });
            continue;
        }
        out.push(s);
    }
    b.stmts = out;
}

/// Void functions: checks before every `return`, and at the end of the body
/// when it can fall through.
pub fn rewrite_returns_for_ensure_void(b: &mut Block, checks: &[(Expr, String, Span)]) {
    checks_before_returns(b, checks);
    if !b.stmts.iter().any(stmt_diverges) {
        b.stmts.extend(ensure_stmts(checks));
    }
}

fn checks_before_returns(b: &mut Block, checks: &[(Expr, String, Span)]) {
    let mut out = Vec::with_capacity(b.stmts.len());
    for mut s in std::mem::take(&mut b.stmts) {
        nested_blocks_mut(&mut s, &mut |inner| checks_before_returns(inner, checks));
        if matches!(s.kind, StmtKind::Return(None)) {
            out.extend(ensure_stmts(checks));
        }
        out.push(s);
    }
    b.stmts = out;
}

/// `some(name)`, `ok(name)` or `err(name)`: a pattern that binds the whole
/// payload of an optional or a result.
fn binds_whole_payload(p: &ast::Pattern) -> bool {
    match &p.kind {
        PatternKind::Variant(path, subs) if path.len() == 1 && subs.len() == 1 => {
            matches!(path[0].name.as_str(), "some" | "ok" | "err")
                && matches!(&subs[0].kind, PatternKind::Name(n) if n.len() == 1 && n[0].name != "none" && !n[0].name.starts_with(char::is_uppercase))
        }
        _ => false,
    }
}
