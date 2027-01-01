//! Body checking: lowers each function body to TIR while checking types,
//! mutability, claims, borrows of views and control flow.

mod call;
mod expr;
mod stmt;

use super::collect::{Collector, TypeScope};
use super::tir::*;
use super::types::*;
use super::*;
use crate::diag::{DiagExt, Diagnostic, Diagnostics, FileId};
use crate::syntax::ast::{self, ItemKind, MemberKind, ParamMode};
use crate::syntax::token::Span;
use std::collections::{HashMap, HashSet};

pub fn check_program(p: &mut Program, diags: &mut Diagnostics) {
    let asts: Vec<Vec<ast::File>> = p.modules.iter_mut().map(|m| std::mem::take(&mut m.asts)).collect();
    let mut c = Checker { p, diags, asts, f: None, started: HashSet::new(), unknown_global: None };
    c.check_globals();
    c.check_field_defaults();
    // Constants are evaluated after field defaults, because evaluating one
    // that calls a function checks that function's body first.
    c.eval_global_consts();
    for i in 0..c.p.funcs.len() {
        c.check_function(FuncId(i as u32));
    }
    c.check_static_asserts();
    c.check_type_requires();
    c.infer_effects();
    let asts = std::mem::take(&mut c.asts);
    for (m, a) in c.p.modules.iter_mut().zip(asts) {
        m.asts = a;
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Borrow {
    pub root: LocalId,
    pub mutable: bool,
    pub span: Span,
    /// The borrow ends when this scope is popped.
    pub scope: usize,
    pub reason: &'static str,
}

#[derive(Clone, Debug)]
pub(crate) struct ClaimEntry {
    pub root: LocalId,
    pub mutable: bool,
}

#[derive(Default)]
pub(crate) struct Scope {
    pub names: HashMap<String, LocalId>,
    pub locals: Vec<LocalId>,
}

pub(crate) struct ValueBlock {
    pub ty: Option<TyId>,
}

pub(crate) struct LocalInfo {
    /// Scope depth where the local was declared (0 = parameters).
    pub depth: usize,
    /// For view locals: the locals whose memory the view refers to. Empty = static.
    pub roots: Vec<LocalId>,
    /// For view locals: writes through the view are allowed.
    pub view_mut: bool,
    /// Parameter explicitly declared `mut` (writes allowed without `claim`).
    pub declared_mut: bool,
    /// Local declared without `mut`: it cannot change after it is initialized.
    pub immutable: bool,
    /// Local declared with `mut`.
    pub declared_with_mut: bool,
    /// Assigned, changed or borrowed by a view (for the "`mut` but never changes" warning).
    pub changed: bool,
}

pub(crate) struct FnState {
    pub module: ModuleId,
    pub file: FileId,
    pub locals: Vec<Local>,
    pub info: Vec<LocalInfo>,
    pub scopes: Vec<Scope>,
    pub self_local: Option<LocalId>,
    pub self_ty: Option<TyId>,
    pub owner: Option<AdtId>,
    pub ret: TyId,
    pub err: Option<TyId>,
    pub kind: FuncKind,
    pub type_scope: TypeScope,
    /// Loop depth inside the innermost region (or function).
    pub loops: u32,
    pub saved_loops: Vec<u32>,
    pub value_blocks: Vec<ValueBlock>,
    pub regions: u32,
    pub unsafe_depth: u32,
    pub defer_depth: u32,
    pub claims: Vec<ClaimEntry>,
    pub borrows: Vec<Borrow>,
    /// Inside a `by parallel` region body: outer locals are read-only.
    pub parallel_scope: Option<usize>,
    pub effects: Effects,
    /// Set while checking a `match` arm whose binding takes ownership of the
    /// payload of a temporary value (`ok(v)` on a call result, for example).
    pub owned_binding: bool,
}

pub(crate) struct Checker<'p> {
    pub p: &'p mut Program,
    pub diags: &'p mut Diagnostics,
    pub asts: Vec<Vec<ast::File>>,
    pub f: Option<FnState>,
    /// Functions whose bodies have been (or are being) checked. A body can be
    /// checked early, when a constant calls the function.
    pub started: HashSet<FuncId>,
    /// Set when an expression uses a constant whose type is not known yet.
    pub unknown_global: Option<GlobalId>,
}

/// What a name in an expression refers to.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ValueRes {
    Local(LocalId),
    /// A field of `self` used without `self.` inside a method.
    SelfField(u32),
    /// A field reached through a `with` component of `self`.
    SelfComponentField(u32, u32),
    Symbol(Symbol),
    ConstParam(ParamId),
}

impl<'p> Checker<'p> {
    pub fn fs(&mut self) -> &mut FnState {
        self.f.as_mut().expect("inside a function")
    }

    pub fn fsr(&self) -> &FnState {
        self.f.as_ref().expect("inside a function")
    }

    pub fn file(&self) -> FileId {
        self.f.as_ref().map_or(FileId(0), |f| f.file)
    }

    pub fn module(&self) -> ModuleId {
        self.f.as_ref().map_or(ModuleId(0), |f| f.module)
    }

    pub fn err(&mut self, code: &'static str, span: Span, message: impl Into<String>, label: impl Into<String>) -> &mut Diagnostic {
        let file = self.file();
        self.diags.push(Diagnostic::error(code, message).at(file, span, label));
        self.diags.list.last_mut().unwrap()
    }

    pub fn warn(&mut self, code: &'static str, span: Span, message: impl Into<String>, label: impl Into<String>) -> &mut Diagnostic {
        let file = self.file();
        self.diags.push(Diagnostic::warning(code, message).at(file, span, label));
        self.diags.list.last_mut().unwrap()
    }

    pub fn resolve_type(&mut self, t: &ast::TypeExpr) -> TyId {
        let scope = self.f.as_ref().map(|f| f.type_scope.clone()).unwrap_or_default();
        let mut c = Collector::new(self.p, self.diags);
        let ty = c.resolve_type(t, &scope);
        let pending = std::mem::take(&mut c.pending_bounds);
        for (ty, file, span) in pending {
            c.check_type_bounds(ty, file, span);
        }
        ty
    }

    pub fn ty_name(&self, t: TyId) -> String {
        self.p.ty_name(t)
    }

    // ----- scopes and locals ---------------------------------------------

    pub fn push_scope(&mut self) {
        self.fs().scopes.push(Scope::default());
    }

    /// Pops a scope, ending the borrows it held, and returns its locals.
    pub fn pop_scope(&mut self) -> Vec<LocalId> {
        let f = self.fs();
        let depth = f.scopes.len() - 1;
        f.borrows.retain(|b| b.scope < depth);
        let scope = f.scopes.pop().unwrap();
        let locals = scope.locals;
        let unused: Vec<LocalId> = locals.iter().copied().filter(|l| !f.locals[l.0 as usize].used && !f.locals[l.0 as usize].name.starts_with('_')).collect();
        for l in &unused {
            let local = &self.fsr().locals[l.0 as usize];
            if local.param.is_none() {
                let (name, span) = (local.name.clone(), local.span);
                self.warn("V0001", span, format!("unused variable `{name}`"), "never read")
                    .help(format!("remove it, or name it `_{name}` if that is intentional"));
            }
        }
        for l in &locals {
            let info = &self.fsr().info[l.0 as usize];
            let local = &self.fsr().locals[l.0 as usize];
            if info.declared_with_mut && !info.changed && !unused.contains(l) && !local.name.starts_with('_') {
                let (name, span) = (local.name.clone(), local.span);
                self.warn("V0006", span, format!("`{name}` is declared `mut` but never changes"), "never changed")
                    .help(format!("remove `mut`: `{name} = ...`"));
            }
        }
        locals
    }

    pub fn depth(&self) -> usize {
        self.fsr().scopes.len() - 1
    }

    pub fn declare_local(&mut self, name: &str, ty: TyId, span: Span, param: Option<ParamMode>) -> LocalId {
        let f = self.fs();
        let id = LocalId(f.locals.len() as u32);
        f.locals.push(Local { name: name.to_string(), ty, span, param, is_ref: false, used: param.is_some() });
        let depth = f.scopes.len() - 1;
        f.info.push(LocalInfo {
            depth: if param.is_some() { 0 } else { depth },
            roots: Vec::new(),
            view_mut: false,
            declared_mut: false,
            immutable: false,
            declared_with_mut: false,
            changed: false,
        });
        let scope = f.scopes.last_mut().unwrap();
        scope.names.insert(name.to_string(), id);
        scope.locals.push(id);
        id
    }

    pub fn find_local(&self, name: &str) -> Option<LocalId> {
        let f = self.f.as_ref()?;
        f.scopes.iter().rev().find_map(|s| s.names.get(name).copied())
    }

    pub fn local(&self, id: LocalId) -> &Local {
        &self.fsr().locals[id.0 as usize]
    }

    pub fn mark_used(&mut self, id: LocalId) {
        self.fs().locals[id.0 as usize].used = true;
    }

    /// Resolves a bare name in an expression.
    pub fn lookup_value(&mut self, name: &str) -> Option<ValueRes> {
        if let Some(l) = self.find_local(name) {
            return Some(ValueRes::Local(l));
        }
        if let Some(f) = &self.f {
            if let (Some(owner), Some(_)) = (f.owner, f.self_local) {
                let def = &self.p.adts[owner.0 as usize];
                if let Some(i) = def.fields.iter().position(|fd| fd.name == name) {
                    return Some(ValueRes::SelfField(i as u32));
                }
                for (ci, c) in def.components.iter().enumerate() {
                    if let TyKind::Adt(ca, _) = self.p.types.kind(*c) {
                        if let Some(i) = self.p.adts[ca.0 as usize].fields.iter().position(|fd| fd.name == name) {
                            return Some(ValueRes::SelfComponentField(ci as u32, i as u32));
                        }
                    }
                }
            }
            if let Some(p) = f.type_scope.generics.get(name) {
                if self.p.params[p.0 as usize].const_ty.is_some() {
                    return Some(ValueRes::ConstParam(*p));
                }
            }
        }
        let module = self.module();
        let c = Collector::new(self.p, self.diags);
        c.lookup(module, name).map(ValueRes::Symbol)
    }

    // ----- functions -------------------------------------------------------

    fn find_func_ast(&self, aref: AstRef) -> Option<FuncAst> {
        let item = self.asts[aref.module.0 as usize][aref.file_index as usize].items.get(aref.item as usize)?;
        Some(match (&item.kind, aref.member) {
            (ItemKind::Func(f), None) => FuncAst::Func(f.clone()),
            (ItemKind::Test { body, .. }, None) => FuncAst::Test(body.clone()),
            (ItemKind::Type(t), Some(mi)) => member_ast(&t.members[mi as usize], aref.sub)?,
            (ItemKind::Enum(e), Some(mi)) => member_ast(&e.members[mi as usize], aref.sub)?,
            (ItemKind::Interface(i), Some(mi)) => FuncAst::Func(i.methods[mi as usize].clone()),
            (ItemKind::Impl(imp), Some(mi)) => FuncAst::Func(imp.methods[mi as usize].clone()),
            _ => return None,
        })
    }

    fn type_scope_for(&mut self, id: FuncId) -> TypeScope {
        let def = &self.p.funcs[id.0 as usize];
        let module = def.module;
        let mut scope = TypeScope { module: Some(module), file: def.file, self_ty: def.self_ty, ..Default::default() };
        let mut params: Vec<ParamId> = def.generics.clone();
        if let Some(owner) = def.owner {
            params.extend(self.p.adts[owner.0 as usize].generics.iter().copied());
        }
        if let Some(iface) = def.iface {
            params.extend(self.p.ifaces[iface.0 as usize].generics.iter().copied());
        }
        // Impl generics: find the impl containing this method.
        for imp in &self.p.impls {
            if imp.methods.values().any(|f| *f == id) {
                params.extend(imp.generics.iter().copied());
                if def.self_ty.is_none() {
                    scope.self_ty = Some(imp.target);
                }
            }
        }
        for p in params {
            scope.generics.insert(self.p.params[p.0 as usize].name.clone(), p);
        }
        scope
    }

    fn check_function(&mut self, id: FuncId) {
        if !self.started.insert(id) {
            return;
        }
        let def = self.p.funcs[id.0 as usize].clone();
        let Some(aref) = def.ast else { return };
        let Some(fast) = self.find_func_ast(aref) else { return };
        let (body, contracts, func_tactics_ast) = match &fast {
            FuncAst::Func(f) => (f.body.clone(), f.contracts.clone(), f.tactics.clone()),
            FuncAst::Test(b) => (Some(ast::Body::Block(b.clone())), Vec::new(), Vec::new()),
            FuncAst::Deinit(b) => (Some(ast::Body::Block(b.clone())), Vec::new(), Vec::new()),
            FuncAst::Getter(b) => (Some(b.clone()), Vec::new(), Vec::new()),
            FuncAst::Setter(b) => (Some(ast::Body::Block(b.clone())), Vec::new(), Vec::new()),
        };
        let _ = func_tactics_ast;
        let Some(body) = body else {
            if !def.is_extern && def.kind != FuncKind::InterfaceMethod {
                let file = def.file;
                self.diags.push(
                    Diagnostic::error("V0102", format!("function `{}` has no body", def.name))
                        .at(file, def.span, "missing body")
                        .help("add a body: `[ ... ]` or `= expression`; use `extern func` for functions defined in C"),
                );
            }
            return;
        };
        if def.is_extern {
            return;
        }
        let type_scope = self.type_scope_for(id);
        let owner = def.owner.or_else(|| {
            def.self_ty.and_then(|t| match self.p.types.kind(t) {
                TyKind::Adt(a, _) => Some(*a),
                _ => None,
            })
        });
        self.f = Some(FnState {
            module: def.module,
            file: def.file,
            locals: Vec::new(),
            info: Vec::new(),
            scopes: vec![Scope::default()],
            self_local: None,
            self_ty: def.self_ty,
            owner: if def.receiver.is_some() || def.kind == FuncKind::Init { owner } else { None },
            ret: def.ret,
            err: def.error,
            kind: def.kind,
            type_scope,
            loops: 0,
            saved_loops: Vec::new(),
            value_blocks: Vec::new(),
            regions: 0,
            unsafe_depth: u32::from(def.is_unsafe),
            defer_depth: 0,
            claims: Vec::new(),
            borrows: Vec::new(),
            parallel_scope: None,
            effects: Effects::default(),
            owned_binding: false,
        });
        // `self` is local 0 for methods and initializers.
        if def.kind == FuncKind::Init {
            let ty = def.ret;
            let l = self.declare_local("self", ty, def.span, None);
            self.fs().locals[l.0 as usize].used = true;
            self.fs().self_local = Some(l);
        } else if let (Some(mode), Some(ty)) = (def.receiver, def.self_ty) {
            let l = self.declare_local("self", ty, def.span, Some(mode));
            let explicit_mut =
                matches!(def.kind, FuncKind::Deinit | FuncKind::Setter) || matches!(&fast, FuncAst::Func(f) if matches!(f.receiver, Some((ParamMode::Mut, _))));
            self.fs().info[l.0 as usize].declared_mut = explicit_mut;
            self.fs().self_local = Some(l);
        }
        let declared_muts: HashSet<String> = match &fast {
            FuncAst::Func(f) => f.params.iter().filter(|p| p.mode == ParamMode::Mut).map(|p| p.name.name.clone()).collect(),
            _ => HashSet::new(),
        };
        for p in &def.params {
            let l = self.declare_local(&p.name, p.ty, p.span, Some(p.mode));
            if declared_muts.contains(&p.name) {
                self.fs().info[l.0 as usize].declared_mut = true;
            }
            if p.mode == ParamMode::Own {
                // An owned parameter behaves like a local variable.
                self.fs().info[l.0 as usize].declared_mut = true;
            }
        }
        let mut stmts = Vec::new();
        // Preconditions.
        for c in contracts.iter().filter(|c| c.kind == ast::ContractKind::Require) {
            let cond = self.check_expr(&c.cond, Some(BOOL));
            let cond = self.coerce(cond, BOOL, c.cond.span);
            let text = self.source_text(c.cond.span);
            if self.p.target.contracts {
                stmts.push(Stmt { kind: StmtKind::Contract(cond, format!("require {text}")), span: c.span });
            }
        }
        let ensures: Vec<ast::Contract> = contracts.iter().filter(|c| c.kind == ast::ContractKind::Ensure).cloned().collect();
        let mut result_local = None;
        if !ensures.is_empty() && def.ret != VOID {
            let l = self.declare_local("result", def.ret, def.span, None);
            self.fs().locals[l.0 as usize].used = true;
            result_local = Some(l);
        }
        let mut ensure_checks = Vec::new();
        for c in &ensures {
            let cond = self.check_expr(&c.cond, Some(BOOL));
            let cond = self.coerce(cond, BOOL, c.cond.span);
            let text = self.source_text(c.cond.span);
            ensure_checks.push((cond, format!("ensure {text}"), c.span));
        }
        let mut block = match &body {
            ast::Body::Block(b) => {
                let mut tb = self.check_block_in_scope(b);
                // Falling off the end of a function that returns a value is an error.
                if def.ret != VOID && def.ret != NEVER && !matches!(def.kind, FuncKind::Init) && !block_diverges(&tb) {
                    let end = Span { start: b.span.end.saturating_sub(1), end: b.span.end };
                    let is_entry = Some(def.module) == self.p.entry_module
                        && matches!(self.p.modules[def.module.0 as usize].items.get("main"), Some((Symbol::Func(f), _)) if *f == id)
                        && def.ret == I32 && def.error.is_none() && def.params.is_empty() && def.generics.is_empty();
                    if is_entry {
                        tb.stmts.push(Stmt { kind: StmtKind::Return(Some(Expr { kind: ExprKind::Int(0), ty: I32, span: end })), span: end });
                    } else {
                        let rn = self.ty_name(def.ret);
                        self.err("V0211", end, format!("function `{}` can reach its end without returning a `{rn}`", def.name), "missing `return`")
                            .help("add a `return` statement on every path");
                    }
                }
                if def.kind == FuncKind::Init {
                    let self_l = self.fsr().self_local.unwrap();
                    tb.stmts.push(Stmt { kind: StmtKind::Return(Some(Expr { kind: ExprKind::Move(self_l), ty: def.ret, span: b.span })), span: b.span });
                }
                tb
            }
            ast::Body::Expr(e) => {
                let expected = if def.ret == VOID { None } else { Some(def.ret) };
                let v = self.check_expr(e, expected);
                let span = e.span;
                let stmt = if def.ret == VOID {
                    StmtKind::Expr(v)
                } else {
                    let v = self.coerce_return(v, span);
                    self.check_return_view(&v, span);
                    StmtKind::Return(Some(v))
                };
                Block { stmts: vec![Stmt { kind: stmt, span }], locals: Vec::new(), span }
            }
        };
        if def.kind == FuncKind::Init {
            self.check_init_fields(&block, def.ret, def.span);
            // Field defaults first, then the body.
            let self_l = self.fsr().self_local.unwrap();
            let init = self.default_struct_value(def.ret, def.span);
            stmts.push(Stmt { kind: StmtKind::Let(self_l, Some(init)), span: def.span });
        }
        if let Some(rl) = result_local {
            // Rewrite returns as `result = value; check ensures; return result` by wrapping.
            stmt::rewrite_returns_for_ensure(&mut block, rl, &ensure_checks, self.p.target.contracts);
            stmts.push(Stmt { kind: StmtKind::Let(rl, None), span: def.span });
        } else if !ensure_checks.is_empty() && self.p.target.contracts {
            stmt::rewrite_returns_for_ensure_void(&mut block, &ensure_checks);
        }
        stmts.extend(block.stmts);
        let mut top_locals = self.fsr().scopes[0].locals.clone();
        top_locals.extend(block.locals);
        let f = self.f.take().unwrap();
        let def = &mut self.p.funcs[id.0 as usize];
        def.locals = f.locals;
        def.body = Some(Block { stmts, locals: top_locals, span: body_span(&body) });
        def.effects = f.effects;
        def.checked = true;
        if def.kind == FuncKind::Test {
            def.ret = VOID;
        }
    }

    pub fn source_text(&self, span: Span) -> String {
        let file = self.file();
        let text = &self.p.sources.get(file).text;
        text.get(span.start as usize..span.end as usize).unwrap_or("").to_string()
    }

    /// The value of a type built from its field defaults (for `init`).
    pub fn default_struct_value(&mut self, ty: TyId, span: Span) -> Expr {
        let Some((adt, subst)) = self.p.adt_subst(ty) else {
            return Expr { kind: ExprKind::Void, ty, span };
        };
        let def = self.p.adts[adt.0 as usize].clone();
        let mut fields = Vec::new();
        for f in &def.fields {
            let fty = self.p.types.subst(f.ty, &subst);
            fields.push(match &f.default {
                Some(d) => d.clone(),
                None => Expr { kind: ExprKind::Builtin(Builtin::Zeroed(fty), Vec::new()), ty: fty, span },
            });
        }
        let mut components = Vec::new();
        for c in &def.components {
            let cty = self.p.types.subst(*c, &subst);
            components.push(self.default_struct_value(cty, span));
        }
        let gargs = match self.p.types.kind(ty) {
            TyKind::Adt(_, a) => a.clone(),
            _ => Vec::new(),
        };
        Expr { kind: ExprKind::Struct { adt, gargs, fields, components }, ty, span }
    }

    /// Every field without a default must be assigned by `init` before it ends.
    fn check_init_fields(&mut self, block: &Block, ty: TyId, span: Span) {
        let Some((adt, _)) = self.p.adt_subst(ty) else { return };
        let def = self.p.adts[adt.0 as usize].clone();
        let self_l = self.fsr().self_local.unwrap();
        let mut assigned = HashSet::new();
        stmt::collect_assigned_fields(block, self_l, &mut assigned);
        for (i, f) in def.fields.iter().enumerate() {
            if f.default.is_none()
                && !assigned.contains(&(i as u32))
                && !self.p.types.is_numeric(f.ty)
                && !matches!(self.p.types.kind(f.ty), TyKind::Bool | TyKind::Optional(_) | TyKind::Ptr(_))
            {
                let (n, fspan) = (f.name.clone(), f.span);
                let file = def.file;
                let d = self.err("V0212", span, format!("`init` does not initialize field `{n}`"), "field left uninitialized");
                d.secondary.push(crate::diag::Label { file, span: fspan, text: "declared here without a default".into() });
                d.help.push(format!("assign `self.{n} = ...` in `init`, or give the field a default value"));
            }
        }
    }

    // ----- compile-time calls ----------------------------------------------

    /// Before a constant expression is evaluated: checks the bodies of the
    /// functions it calls, and of the functions those call, so that the
    /// evaluator can run them. Functions still being checked (a constant
    /// inside a function that calls itself) are left alone; evaluating them
    /// then reports that the body is not ready.
    pub(crate) fn prepare_const_calls(&mut self, e: &Expr) {
        // The calls in the expression, and in the constants it refers to.
        let mut todo = Vec::new();
        let mut globals = Vec::new();
        visit_expr(e, &mut |x| match &x.kind {
            ExprKind::Call { func, .. } => todo.push(*func),
            ExprKind::Global(g) => globals.push(*g),
            _ => {}
        });
        let mut seen_globals = HashSet::new();
        while let Some(g) = globals.pop() {
            if !seen_globals.insert(g) {
                continue;
            }
            if let Some(init) = &self.p.globals[g.0 as usize].init {
                visit_expr(init, &mut |x| match &x.kind {
                    ExprKind::Call { func, .. } => todo.push(*func),
                    ExprKind::Global(g) => globals.push(*g),
                    _ => {}
                });
            }
        }
        let mut seen = HashSet::new();
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            if !self.started.contains(&id) {
                let saved = self.f.take();
                self.check_function(id);
                self.f = saved;
            }
            if let Some(body) = &self.p.funcs[id.0 as usize].body {
                collect_callees(body, &mut todo);
            }
        }
    }

    // ----- globals, defaults, assertions -----------------------------------

    fn check_globals(&mut self) {
        // A constant can refer to one declared after it. If its type cannot be
        // worked out yet for that reason, it is checked again after the others.
        let mut pending: Vec<usize> = (0..self.p.globals.len()).collect();
        loop {
            let before = pending.len();
            pending.retain(|&g| !self.check_global(g, false));
            if pending.is_empty() {
                return;
            }
            if pending.len() == before {
                break;
            }
        }
        for g in pending {
            self.check_global(g, true);
        }
    }

    /// Checks one global's initializer. Without `last_try`, gives up (returns
    /// false, reporting nothing) when it refers to a global whose type is not
    /// known yet.
    fn check_global(&mut self, g: usize, last_try: bool) -> bool {
        let def = self.p.globals[g].clone();
        let m = def.module;
        let mut found = None;
        for (fi, file_ast) in self.asts[m.0 as usize].iter().enumerate() {
            for item in &file_ast.items {
                match &item.kind {
                    ItemKind::Const { name, value, .. } if name.name == def.name && !def.mutable => found = Some((fi, Some(value.clone()))),
                    ItemKind::Var { name, value, .. } if name.name == def.name && def.mutable => found = Some((fi, value.clone())),
                    _ => {}
                }
            }
        }
        let Some((fi, Some(value))) = found else { return true };
        let file = self.p.modules[m.0 as usize].files[fi];
        let diag_count = self.diags.list.len();
        self.unknown_global = None;
        self.f = Some(self.empty_state(m, file));
        let expected = if def.ty == ERROR { None } else { Some(def.ty) };
        let e = self.check_expr(&value, expected);
        let e = match expected {
            Some(t) => self.coerce(e, t, value.span),
            None => self.default_literal(e),
        };
        self.f = None;
        if let Some(other) = self.unknown_global.take() {
            if !last_try {
                self.diags.list.truncate(diag_count);
                return false;
            }
            let other_name = self.p.globals[other.0 as usize].name.clone();
            self.f = Some(self.empty_state(m, file));
            self.err(
                "V0403",
                value.span,
                format!("the value of `{}` depends on itself", def.name),
                format!("uses `{other_name}`, which needs `{}` first", def.name),
            );
            self.f = None;
            return true;
        }
        self.p.globals[g].ty = e.ty;
        self.p.globals[g].init = Some(e);
        self.p.globals[g].init_span = Some((file, value.span));
        true
    }

    /// Computes the value of every global constant.
    fn eval_global_consts(&mut self) {
        for g in 0..self.p.globals.len() {
            let def = &self.p.globals[g];
            if def.mutable || def.value.is_some() {
                continue;
            }
            let (Some(e), Some((file, span))) = (def.init.clone(), def.init_span) else { continue };
            self.prepare_const_calls(&e);
            match super::consteval::eval_const(self.p, &e) {
                Ok(v) => self.p.globals[g].value = Some(v),
                Err(msg) => {
                    let module = self.p.globals[g].module;
                    self.f = Some(self.empty_state(module, file));
                    self.err("V0403", span, "constant value must be computable at compile time", msg);
                    self.f = None;
                }
            }
        }
    }

    pub fn empty_state(&self, m: ModuleId, file: FileId) -> FnState {
        FnState {
            module: m,
            file,
            locals: Vec::new(),
            info: Vec::new(),
            scopes: vec![Scope::default()],
            self_local: None,
            self_ty: None,
            owner: None,
            ret: VOID,
            err: None,
            kind: FuncKind::Normal,
            type_scope: TypeScope { module: Some(m), file, ..Default::default() },
            loops: 0,
            saved_loops: Vec::new(),
            value_blocks: Vec::new(),
            regions: 0,
            unsafe_depth: 0,
            defer_depth: 0,
            claims: Vec::new(),
            borrows: Vec::new(),
            parallel_scope: None,
            effects: Effects::default(),
            owned_binding: false,
        }
    }

    fn check_field_defaults(&mut self) {
        for a in 0..self.p.adts.len() {
            let def = self.p.adts[a].clone();
            let m = def.module;
            let Some((fi, members)) = self.find_type_members(m, &def.name) else { continue };
            let file = self.p.modules[m.0 as usize].files[fi];
            let mut state = self.empty_state(m, file);
            let generics: Vec<ParamId> = def.generics.clone();
            for p in generics {
                state.type_scope.generics.insert(self.p.params[p.0 as usize].name.clone(), p);
            }
            self.f = Some(state);
            let mut index = 0;
            for member in &members {
                if let MemberKind::Field { default, .. } = &member.kind {
                    if let Some(d) = default {
                        let fty = self.p.adts[a].fields[index].ty;
                        let e = self.check_expr(d, Some(fty));
                        let e = self.coerce(e, fty, d.span);
                        self.p.adts[a].fields[index].default = Some(e);
                    }
                    index += 1;
                }
            }
            self.f = None;
        }
    }

    fn find_type_members(&self, m: ModuleId, name: &str) -> Option<(usize, Vec<ast::Member>)> {
        for (fi, file) in self.asts[m.0 as usize].iter().enumerate() {
            for item in &file.items {
                if let ItemKind::Type(t) = &item.kind {
                    if t.name.name == name {
                        return Some((fi, t.members.clone()));
                    }
                }
            }
        }
        None
    }

    fn check_static_asserts(&mut self) {
        for m in 0..self.p.modules.len() {
            for fi in 0..self.asts[m].len() {
                let asserts: Vec<(ast::Expr, Option<String>)> = self.asts[m][fi]
                    .items
                    .iter()
                    .filter_map(|i| match &i.kind {
                        ItemKind::StaticAssert { cond, message } => Some((cond.clone(), message.clone())),
                        _ => None,
                    })
                    .collect();
                if asserts.is_empty() {
                    continue;
                }
                let file = self.p.modules[m].files[fi];
                self.f = Some(self.empty_state(ModuleId(m as u32), file));
                for (cond, message) in asserts {
                    let e = self.check_expr(&cond, Some(BOOL));
                    let e = self.coerce(e, BOOL, cond.span);
                    self.prepare_const_calls(&e);
                    match super::consteval::eval_const(self.p, &e) {
                        Ok(Value::Bool(true)) => {}
                        Ok(Value::Bool(false)) => {
                            let text = self.source_text(cond.span);
                            let msg = message.unwrap_or_else(|| format!("assertion `{text}` failed"));
                            let detail = super::consteval::explain_failure(self.p, &e);
                            let d = self.err("V0404", cond.span, format!("compile-time assertion failed: {msg}"), "evaluated to false");
                            if let Some(detail) = detail {
                                d.notes.push(detail);
                            }
                        }
                        Ok(_) => {
                            self.err("V0404", cond.span, "compile-time assertion is not a boolean", "expected bool");
                        }
                        Err(msg) => {
                            self.err("V0403", cond.span, "assertion cannot be evaluated at compile time", msg);
                        }
                    }
                }
                self.f = None;
            }
        }
    }

    /// `type Vector[T, N] require N > 0`: check every instance used by the program.
    fn check_type_requires(&mut self) {
        // Collect requirement expressions first.
        for a in 0..self.p.adts.len() {
            let def = self.p.adts[a].clone();
            let m = def.module;
            let mut contracts = None;
            let mut fi_found = 0;
            for (fi, file) in self.asts[m.0 as usize].iter().enumerate() {
                for item in &file.items {
                    if let ItemKind::Type(t) = &item.kind {
                        if t.name.name == def.name && !t.contracts.is_empty() {
                            contracts = Some(t.contracts.clone());
                            fi_found = fi;
                        }
                    }
                }
            }
            let Some(contracts) = contracts else { continue };
            let file = self.p.modules[m.0 as usize].files[fi_found];
            let mut state = self.empty_state(m, file);
            for p in &def.generics {
                state.type_scope.generics.insert(self.p.params[p.0 as usize].name.clone(), *p);
            }
            self.f = Some(state);
            let mut reqs = Vec::new();
            for c in &contracts {
                let e = self.check_expr(&c.cond, Some(BOOL));
                let e = self.coerce(e, BOOL, c.cond.span);
                let text = self.source_text(c.cond.span);
                reqs.push((e, text));
            }
            self.f = None;
            self.p.adts[a].requires = reqs;
        }
        // Evaluate for every concrete instance in the type table.
        let mut reported = HashSet::new();
        for t in 0..self.p.types.len() {
            let ty = TyId(t as u32);
            let TyKind::Adt(a, args) = self.p.types.kind(ty).clone() else { continue };
            if self.p.types.has_params(ty) {
                continue;
            }
            let def = &self.p.adts[a.0 as usize];
            if def.requires.is_empty() {
                continue;
            }
            let subst: HashMap<ParamId, GArg> = def.generics.iter().copied().zip(args.iter().copied()).collect();
            for (req, text) in def.requires.clone() {
                match super::consteval::eval_const_with(self.p, &req, &subst) {
                    Ok(Value::Bool(false)) if reported.insert((ty, text.clone())) => {
                        let tn = self.p.ty_name(ty);
                        let def = &self.p.adts[a.0 as usize];
                        self.diags.push(
                            Diagnostic::error("V0405", format!("`{tn}` violates its requirement `require {text}`"))
                                .at(def.file, def.span, "requirement declared here")
                                .help("choose generic arguments that satisfy the requirement"),
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    /// Propagates impurity through the call graph (fixpoint).
    fn infer_effects(&mut self) {
        let n = self.p.funcs.len();
        let mut callees: Vec<Vec<FuncId>> = vec![Vec::new(); n];
        for (i, f) in self.p.funcs.iter().enumerate() {
            if let Some(body) = &f.body {
                collect_callees(body, &mut callees[i]);
            }
        }
        for (i, f) in self.p.funcs.iter_mut().enumerate() {
            if f.is_extern {
                f.effects.impure = true;
                f.effects.io = true;
            }
            let _ = i;
        }
        let mut changed = true;
        while changed {
            changed = false;
            for i in 0..n {
                if self.p.funcs[i].effects.impure {
                    continue;
                }
                if callees[i].iter().any(|c| self.p.funcs[c.0 as usize].effects.impure) {
                    self.p.funcs[i].effects.impure = true;
                    changed = true;
                }
            }
        }
    }
}

enum FuncAst {
    Func(ast::Func),
    Test(ast::Block),
    Deinit(ast::Block),
    Getter(ast::Body),
    Setter(ast::Block),
}

fn member_ast(m: &ast::Member, sub: Option<u32>) -> Option<FuncAst> {
    Some(match &m.kind {
        MemberKind::Method(f) | MemberKind::Init(f) => FuncAst::Func(f.clone()),
        MemberKind::Deinit(b) => FuncAst::Deinit(b.clone()),
        MemberKind::Property { get, set, .. } => match sub {
            Some(0) => FuncAst::Getter(get.clone()?),
            Some(1) => {
                let (_, b) = set.clone()?;
                FuncAst::Setter(b)
            }
            _ => return None,
        },
        MemberKind::Field { .. } => return None,
    })
}

fn body_span(b: &ast::Body) -> Span {
    match b {
        ast::Body::Block(b) => b.span,
        ast::Body::Expr(e) => e.span,
    }
}

/// Whether control never falls off the end of the block.
pub fn block_diverges(b: &Block) -> bool {
    b.stmts.iter().any(stmt_diverges)
}

pub fn stmt_diverges(s: &Stmt) -> bool {
    match &s.kind {
        StmtKind::Return(_) | StmtKind::Fail(_) => true,
        // A `match` is exhaustive, so it diverges when every arm does.
        StmtKind::Expr(e) => e.ty == NEVER || matches!(&e.kind, ExprKind::Match(_, arms) if !arms.is_empty() && arms.iter().all(|a| block_diverges(&a.body))),
        StmtKind::When(_, t, Some(e)) => block_diverges(t) && block_diverges(e),
        StmtKind::Block(b) | StmtKind::Claim(b) | StmtKind::Unsafe(b) => block_diverges(b),
        StmtKind::While(cond, body, _) => matches!(cond.kind, ExprKind::Bool(true)) && !contains_break(body),
        _ => false,
    }
}

/// The block always leaves through `return`, `fail`, `break` or `continue` (used by
/// value blocks such as `ask ... else [ continue ]`; unlike `stmt_diverges`, a loop jump counts).
pub fn block_leaves(b: &Block) -> bool {
    b.stmts.last().is_some_and(|s| match &s.kind {
        StmtKind::Break | StmtKind::Continue => true,
        StmtKind::When(_, t, Some(e)) => block_leaves(t) && block_leaves(e),
        StmtKind::Block(x) | StmtKind::Unsafe(x) => block_leaves(x),
        _ => stmt_diverges(s),
    })
}

/// Whether a `break` in the block leaves the loop it is in: also inside
/// `match` arms and other expressions, but not inside a nested loop (whose
/// `break`s are its own).
fn contains_break(b: &Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::Break => true,
        StmtKind::When(c, t, e) => expr_breaks(c) || contains_break(t) || e.as_ref().is_some_and(contains_break),
        StmtKind::Block(b) | StmtKind::Claim(b) | StmtKind::Unsafe(b) => contains_break(b),
        StmtKind::While(c, _, _) => expr_breaks(c),
        StmtKind::Let(_, Some(e)) | StmtKind::Expr(e) | StmtKind::Return(Some(e)) | StmtKind::Yield(e) | StmtKind::Fail(e) => expr_breaks(e),
        StmtKind::Assign(a, b) | StmtKind::OpAssign(_, a, b) => expr_breaks(a) || expr_breaks(b),
        _ => false,
    })
}

fn expr_breaks(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Match(scrut, arms) => expr_breaks(scrut) || arms.iter().any(|a| a.guard.as_ref().is_some_and(expr_breaks) || contains_break(&a.body)),
        ExprKind::Block(b) => contains_break(b),
        _ => expr_children(e).into_iter().any(expr_breaks),
    }
}

/// The sub-expressions of an expression, not counting blocks (`match` arms, block expressions).
fn expr_children(e: &Expr) -> Vec<&Expr> {
    match &e.kind {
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
        | ExprKind::Try(b)
        | ExprKind::Await(b)
        | ExprKind::ToDyn(b, _, _)
        | ExprKind::ArrayRepeat(b, _)
        | ExprKind::Is(b, _) => vec![b],
        ExprKind::Index(a, b)
        | ExprKind::PtrIndex(a, b)
        | ExprKind::StrIndex(a, b)
        | ExprKind::Binary(_, a, b)
        | ExprKind::Coalesce(a, b)
        | ExprKind::StrConcat(a, b) => vec![a, b],
        ExprKind::Slice { base, lo, hi, .. } => {
            let mut v: Vec<&Expr> = vec![base];
            v.extend(lo.as_deref());
            v.extend(hi.as_deref());
            v
        }
        ExprKind::Call { args, .. }
        | ExprKind::CallIface { args, .. }
        | ExprKind::CallDyn { args, .. }
        | ExprKind::Builtin(_, args)
        | ExprKind::Array(args)
        | ExprKind::Spawn { args, .. }
        | ExprKind::Variant { fields: args, .. } => args.iter().collect(),
        ExprKind::CallPtr(c, args) => std::iter::once(&**c).chain(args).collect(),
        ExprKind::Struct { fields, components, .. } => fields.iter().chain(components).collect(),
        ExprKind::Match(s, _) => vec![s],
        _ => Vec::new(),
    }
}

pub fn collect_callees(b: &Block, out: &mut Vec<FuncId>) {
    visit_block(b, &mut |e| {
        if let ExprKind::Call { func, .. } | ExprKind::Spawn { func, .. } = &e.kind {
            out.push(*func);
        }
    });
}

/// Calls `f` on every expression in the block (pre-order).
pub fn visit_block(b: &Block, f: &mut dyn FnMut(&Expr)) {
    for s in &b.stmts {
        visit_stmt(s, f);
    }
}

pub fn visit_stmt(s: &Stmt, f: &mut dyn FnMut(&Expr)) {
    match &s.kind {
        StmtKind::Let(_, Some(e)) | StmtKind::Expr(e) | StmtKind::Return(Some(e)) | StmtKind::Yield(e) | StmtKind::Fail(e) => visit_expr(e, f),
        StmtKind::Contract(e, _) => visit_expr(e, f),
        StmtKind::Assign(a, b) | StmtKind::OpAssign(_, a, b) => {
            visit_expr(a, f);
            visit_expr(b, f);
        }
        StmtKind::Defer(b) | StmtKind::Claim(b) | StmtKind::Unsafe(b) | StmtKind::Block(b) => visit_block(b, f),
        StmtKind::When(c, t, e) => {
            visit_expr(c, f);
            visit_block(t, f);
            if let Some(e) = e {
                visit_block(e, f);
            }
        }
        StmtKind::While(c, b, _) => {
            visit_expr(c, f);
            visit_block(b, f);
        }
        StmtKind::Each { iter, body, .. } => {
            match iter {
                IterKind::Range { lo, hi, .. } => {
                    visit_expr(lo, f);
                    visit_expr(hi, f);
                }
                IterKind::Span(e) | IterKind::Chars(e) => visit_expr(e, f),
                IterKind::Iterator { value, .. } => visit_expr(value, f),
            }
            visit_block(body, f);
        }
        StmtKind::Region { body, .. } => visit_block(body, f),
        StmtKind::Assert(c, m, _) => {
            visit_expr(c, f);
            if let Some(m) = m {
                visit_expr(m, f);
            }
        }
        _ => {}
    }
}

pub fn visit_expr(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    match &e.kind {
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
        | ExprKind::Try(b)
        | ExprKind::Await(b)
        | ExprKind::ToDyn(b, _, _)
        | ExprKind::ArrayRepeat(b, _) => visit_expr(b, f),
        ExprKind::Index(a, b)
        | ExprKind::PtrIndex(a, b)
        | ExprKind::StrIndex(a, b)
        | ExprKind::Binary(_, a, b)
        | ExprKind::Coalesce(a, b)
        | ExprKind::StrConcat(a, b) => {
            visit_expr(a, f);
            visit_expr(b, f);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            visit_expr(base, f);
            if let Some(lo) = lo {
                visit_expr(lo, f);
            }
            if let Some(hi) = hi {
                visit_expr(hi, f);
            }
        }
        ExprKind::Call { args, .. }
        | ExprKind::CallIface { args, .. }
        | ExprKind::CallDyn { args, .. }
        | ExprKind::Builtin(_, args)
        | ExprKind::Array(args)
        | ExprKind::Spawn { args, .. }
        | ExprKind::Variant { fields: args, .. } => {
            for a in args {
                visit_expr(a, f);
            }
        }
        ExprKind::CallPtr(c, args) => {
            visit_expr(c, f);
            for a in args {
                visit_expr(a, f);
            }
        }
        ExprKind::Struct { fields, components, .. } => {
            for a in fields.iter().chain(components) {
                visit_expr(a, f);
            }
        }
        ExprKind::Match(s, arms) => {
            visit_expr(s, f);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    visit_expr(g, f);
                }
                visit_block(&arm.body, f);
            }
        }
        ExprKind::Is(s, _) => visit_expr(s, f),
        ExprKind::Block(b) => visit_block(b, f),
        _ => {}
    }
}
