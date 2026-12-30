//! Function bodies: statements, expressions, cleanup and control flow.
//!
//! Every local is declared at the top of the C function. Values that own
//! resources are dropped at the end of their block in reverse declaration
//! order, and on every early exit (`return`, `break`, `continue`, `yield`,
//! `fail`, `try`). Locals that are moved on some path carry a drop flag.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::{Gen, Pass, Subst, c_string, float_literal, int_ctype, int_literal, int_suffix, sanitize};
use crate::sema::tir::*;
use crate::sema::types::*;
use crate::syntax::ast::{BinOp, ParamMode, UnOp};
use crate::syntax::token::Span;

#[derive(Clone)]
enum Exit {
    Drop { lv: String, ty: TyId, flag: Option<String> },
    Defer(Block),
}

#[derive(Clone)]
enum SKind {
    Func,
    Block,
    Stmt,
    Loop { brk: String, cont: String },
    Value { res: Option<String>, end: String },
}

#[derive(Clone)]
struct Scope {
    kind: SKind,
    exits: Vec<Exit>,
}

pub(crate) struct FnGen<'g, 'p> {
    g: &'g mut Gen<'p>,
    def: FuncDef,
    subst: Subst,
    decls: String,
    out: String,
    indent: usize,
    names: Vec<String>,
    flags: Vec<Option<String>>,
    scopes: Vec<Scope>,
    file_path: String,
    last_line: usize,
    last_line_pos: usize,
    ret_cty: String,
    /// The function's result type when it can fail: `T ! E` as a C struct.
    result_ty: Option<TyId>,
    ret_ty: TyId,
    /// Tactics of the enclosing region, applied to its loops.
    region_tactics: Vec<Vec<TacticKind>>,
    reduction: Option<(LocalId, ReduceOp)>,
}

impl Gen<'_> {
    pub(crate) fn emit_function(&mut self, f: FuncId, gargs: &[GArg], name: &str) {
        let def = self.p.funcs[f.0 as usize].clone();
        let Some(body) = def.body.clone() else { return };
        let subst = self.subst_for(f, gargs);
        let proto = self.prototype_for(&def, name, &subst);
        let mut fg = FnGen::new(self, def, subst);
        fg.function(&body);
        let FnGen { decls, out, .. } = fg;
        let _ = writeln!(self.funcs_out, "{proto} {{\n{decls}{out}}}\n");
    }

    fn prototype_for(&mut self, def: &FuncDef, name: &str, subst: &Subst) -> String {
        // Same as the declaration, without storage attributes that only belong on the prototype.
        self.prototype_pub(def, name, subst)
    }

    pub(crate) fn prototype_pub(&mut self, def: &FuncDef, name: &str, subst: &Subst) -> String {
        let ret = self.ret_ctype(def, subst);
        let mut params = Vec::new();
        if let (Some(mode), Some(self_ty)) = (def.receiver, def.self_ty) {
            let st = self.p.types.subst(self_ty, subst);
            let ct = self.cty(st);
            params.push(match self.pass_of(mode, st) {
                Pass::Ptr => format!("{ct} *self"),
                Pass::Value => format!("{ct} self"),
            });
        }
        for (i, prm) in def.params.iter().enumerate() {
            let t = self.p.types.subst(prm.ty, subst);
            let ct = self.cty(t);
            let pname = format!("p{i}_{}", sanitize(&prm.name));
            params.push(match self.pass_of(prm.mode, t) {
                Pass::Ptr => format!("{ct} *{pname}"),
                Pass::Value => format!("{ct} {pname}"),
            });
        }
        if params.is_empty() {
            params.push("void".into());
        }
        let storage = if def.is_export { "" } else { "static " };
        format!("{storage}{ret} {name}({})", params.join(", "))
    }
}

/// Code for a global initializer that could not be computed at compile time.
pub(crate) fn global_init_expr(g: &mut Gen, e: &Expr) -> String {
    let def = FuncDef {
        name: "<global>".into(),
        path: "<global>".into(),
        module: ModuleId(0),
        file: crate::diag::FileId(0),
        span: e.span,
        kind: FuncKind::Normal,
        owner: None,
        iface: None,
        generics: Vec::new(),
        receiver: None,
        self_ty: None,
        params: Vec::new(),
        ret: VOID,
        error: None,
        is_extern: false,
        is_export: false,
        is_unsafe: false,
        symbol: None,
        public: false,
        tactics: Vec::new(),
        locals: Vec::new(),
        body: None,
        effects: Effects::default(),
        doc: None,
        checked: true,
        ast: None,
        test_name: None,
        moved_locals: Vec::new(),
        impl_of: None,
    };
    let mut fg = FnGen::new(g, def, HashMap::new());
    fg.scopes.push(Scope { kind: SKind::Func, exits: Vec::new() });
    let v = fg.owned(e);
    if fg.decls.is_empty() { v } else { format!("({{ {} {v}; }})", fg.decls.replace('\n', " ")) }
}

/// Whether `e` is a C lvalue (its address can be taken). A field is one only
/// if what it belongs to is: `f().x` is not.
fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Local(_) | ExprKind::Global(_) | ExprKind::Index(..) | ExprKind::PtrIndex(..) | ExprKind::Deref(_) => true,
        ExprKind::Field(b, _) | ExprKind::Component(b, _) | ExprKind::VariantField(b, _, _) => is_place(b),
        _ => false,
    }
}

fn contains_break(b: &Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::Break | StmtKind::Return(_) | StmtKind::Fail(_) => true,
        StmtKind::When(_, t, e) => contains_break(t) || e.as_ref().is_some_and(contains_break),
        StmtKind::Block(x) | StmtKind::Claim(x) | StmtKind::Unsafe(x) => contains_break(x),
        _ => false,
    })
}

impl<'g, 'p> FnGen<'g, 'p> {
    fn new(g: &'g mut Gen<'p>, def: FuncDef, subst: Subst) -> Self {
        let file_path = match def.body.is_some() {
            // The playground's files have no real paths: use the name shown in errors.
            true if g.opts.portable => g.p.sources.get(def.file).display.clone(),
            true => g.p.sources.get(def.file).path.display().to_string(),
            false => String::new(),
        };
        let ret_ty = g.p.types.subst(def.ret, &subst);
        let result_ty = def.error.map(|e| {
            let e = g.p.types.subst(e, &subst);
            g.p.types.intern(TyKind::Result(ret_ty, e))
        });
        let ret_cty = g.ret_ctype(&def, &subst);
        FnGen {
            g,
            def,
            subst,
            decls: String::new(),
            out: String::new(),
            indent: 1,
            names: Vec::new(),
            flags: Vec::new(),
            scopes: Vec::new(),
            file_path,
            last_line: 0,
            last_line_pos: 0,
            ret_cty,
            result_ty,
            ret_ty,
            region_tactics: Vec::new(),
            reduction: None,
        }
    }

    fn t(&mut self, ty: TyId) -> TyId {
        self.g.p.types.subst(ty, &self.subst)
    }

    fn line(&mut self, text: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    fn line_directive(&mut self, span: Span) {
        if !self.g.opts.line_directives || self.file_path.is_empty() {
            return;
        }
        let file = self.g.p.sources.get(self.def.file);
        let (line, _) = file.line_col(span.start);
        // Re-emit when the source line changes, or when C lines were written
        // since the last directive (several statements on one source line).
        if line != self.last_line || self.out.len() != self.last_line_pos {
            self.last_line = line;
            let _ = writeln!(self.out, "#line {line} {}", c_string(self.file_path.as_bytes()));
            self.last_line_pos = self.out.len();
        }
    }

    fn decl(&mut self, text: String) {
        let _ = writeln!(self.decls, "    {text}");
    }

    fn temp(&mut self, ty: TyId) -> String {
        let name = self.g.fresh("t");
        let ct = self.g.cty(ty);
        self.decl(format!("{ct} {name};"));
        name
    }

    fn label(&mut self, prefix: &str) -> String {
        self.g.fresh(prefix)
    }

    // ----- function --------------------------------------------------------

    fn function(&mut self, body: &Block) {
        // Name every local.
        let mut param_index = 0;
        let locals = self.def.locals.clone();
        let moved: HashSet<LocalId> = self.def.moved_locals.iter().copied().collect();
        self.scopes.push(Scope { kind: SKind::Func, exits: Vec::new() });
        for (i, l) in locals.iter().enumerate() {
            let ty = self.t(l.ty);
            let lid = LocalId(i as u32);
            let is_self = l.name == "self" && i == 0 && self.def.receiver.is_some() && l.param.is_some();
            let name = if is_self {
                let mode = self.def.receiver.unwrap();
                match self.g.pass_of(mode, ty) {
                    Pass::Ptr => "(*self)".to_string(),
                    Pass::Value => "self".to_string(),
                }
            } else if let Some(mode) = l.param {
                let pname = format!("p{param_index}_{}", sanitize(&l.name));
                param_index += 1;
                match self.g.pass_of(mode, ty) {
                    Pass::Ptr => format!("(*{pname})"),
                    Pass::Value => pname,
                }
            } else {
                let n = format!("l{i}_{}", sanitize(&l.name));
                let ct = self.g.cty(ty);
                if ty != VOID && ty != NEVER {
                    self.decl(format!("{ct} {n};"));
                }
                n
            };
            self.names.push(name.clone());
            let needs_flag = moved.contains(&lid) && self.g.p.needs_drop(ty);
            if needs_flag {
                let f = format!(
                    "{}_df",
                    if is_self {
                        "self".to_string()
                    } else if l.param.is_some() {
                        name.trim_start_matches("(*").trim_end_matches(')').to_string()
                    } else {
                        name.clone()
                    }
                );
                let init = if l.param == Some(ParamMode::Own) || (is_self && self.def.receiver == Some(ParamMode::Own)) { 1 } else { 0 };
                self.decl(format!("bool {f} = {init};"));
                self.flags.push(Some(f));
            } else {
                self.flags.push(None);
            }
            // Owned parameters are dropped when the function returns.
            let owned_param = (l.param == Some(ParamMode::Own) && !is_self) || (is_self && self.def.receiver == Some(ParamMode::Own));
            if owned_param && self.g.p.needs_drop(ty) {
                let flag = self.flags[i].clone();
                self.scopes[0].exits.push(Exit::Drop { lv: name, ty, flag });
            }
        }
        if self.result_ty.is_some() || (self.ret_ty != VOID && self.ret_ty != NEVER) {
            let rc = self.ret_cty.clone();
            self.decl(format!("{rc} vt_ret;"));
        }
        self.block_body(body, SKind::Block);
        // Falling off the end.
        let has_value = self.result_ty.is_some() || (self.ret_ty != VOID && self.ret_ty != NEVER);
        if has_value {
            if self.result_ty.is_some() && self.ret_ty == VOID {
                self.emit_exits(0);
                let rc = self.ret_cty.clone();
                self.line(&format!("return ({rc}){{ .is_err = 0 }};"));
            } else {
                self.line("vt_panic_unreachable(__FILE__, __LINE__);");
            }
        } else {
            self.emit_exits(0);
        }
        self.scopes.pop();
    }

    // ----- blocks and scopes -------------------------------------------------

    fn block_body(&mut self, b: &Block, kind: SKind) {
        self.block_body_with(b, kind, Vec::new());
    }

    /// Like `block_body`, with cleanups registered before the first statement
    /// (for values a `match` arm took ownership of).
    fn block_body_with(&mut self, b: &Block, kind: SKind, exits: Vec<Exit>) {
        self.scopes.push(Scope { kind, exits });
        for s in &b.stmts {
            self.scopes.push(Scope { kind: SKind::Stmt, exits: Vec::new() });
            self.stmt(s);
            let sc = self.scopes.pop().unwrap();
            self.emit_scope_exits(&sc.exits);
        }
        let sc = self.scopes.pop().unwrap();
        self.emit_scope_exits(&sc.exits);
    }

    fn block(&mut self, b: &Block) {
        self.line("{");
        self.indent += 1;
        self.block_body(b, SKind::Block);
        self.indent -= 1;
        self.line("}");
    }

    fn emit_scope_exits(&mut self, exits: &[Exit]) {
        for e in exits.iter().rev() {
            match e {
                Exit::Drop { lv, ty, flag } => {
                    let df = self.g.drop_fn(*ty);
                    match flag {
                        Some(f) => self.line(&format!("if ({f}) {{ {df}(&{lv}); {f} = 0; }}")),
                        None => self.line(&format!("{df}(&{lv});")),
                    }
                }
                Exit::Defer(b) => {
                    let b = b.clone();
                    self.block(&b);
                }
            }
        }
    }

    /// Emits cleanup for every scope at index `from` and above, innermost first.
    fn emit_exits(&mut self, from: usize) {
        let scopes: Vec<Scope> = self.scopes[from..].to_vec();
        for sc in scopes.iter().rev() {
            self.emit_scope_exits(&sc.exits);
        }
    }

    /// Cleanup code as a string (for use inside expressions).
    fn exits_code(&mut self, from: usize) -> String {
        let saved = std::mem::take(&mut self.out);
        let saved_indent = self.indent;
        self.indent = 0;
        self.emit_exits(from);
        let code = std::mem::replace(&mut self.out, saved);
        self.indent = saved_indent;
        format!("\n{code}")
    }

    fn push_exit_current(&mut self, exit: Exit) {
        // Attach to the innermost non-statement scope.
        let i = self.scopes.iter().rposition(|s| !matches!(s.kind, SKind::Stmt)).unwrap_or(0);
        self.scopes[i].exits.push(exit);
    }

    fn push_temp_exit(&mut self, lv: String, ty: TyId, flag: String) {
        let i = self.scopes.iter().rposition(|s| matches!(s.kind, SKind::Stmt)).unwrap_or(self.scopes.len() - 1);
        self.scopes[i].exits.push(Exit::Drop { lv, ty, flag: Some(flag) });
    }

    // ----- statements ----------------------------------------------------------

    fn stmt(&mut self, s: &Stmt) {
        self.line_directive(s.span);
        match &s.kind {
            StmtKind::Let(l, init) => {
                let ty = self.t(self.def.locals[l.0 as usize].ty);
                let name = self.names[l.0 as usize].clone();
                match init {
                    Some(e) => {
                        if ty == VOID || ty == NEVER {
                            let v = self.expr(e);
                            self.line(&format!("{v};"));
                            return;
                        }
                        let v = self.owned(e);
                        let v = self.hoist_value_block(e, v);
                        self.line(&format!("{name} = {v};"));
                    }
                    None => {
                        let ct = self.g.cty(ty);
                        self.line(&format!("{name} = ({ct}){{0}};"));
                    }
                }
                if self.g.p.needs_drop(ty) {
                    let flag = self.flags[l.0 as usize].clone();
                    if let Some(f) = &flag {
                        self.line(&format!("{f} = 1;"));
                    }
                    self.push_exit_current(Exit::Drop { lv: name, ty, flag });
                }
            }
            StmtKind::Assign(place, value) => {
                let ty = self.t(place.ty);
                let v = self.owned(value);
                let v = self.hoist_value_block(value, v);
                // A write through a raw pointer (`p[i] = v`) does not drop the
                // previous contents: raw memory may be uninitialized, so the
                // unsafe code that owns it decides when values are dropped.
                let raw_write = matches!(place.kind, ExprKind::PtrIndex(..));
                if self.g.p.needs_drop(ty) && !raw_write {
                    let ct = self.g.cty(ty);
                    let df = self.g.drop_fn(ty);
                    if let ExprKind::Local(l) = place.kind {
                        let name = self.names[l.0 as usize].clone();
                        match self.flags[l.0 as usize].clone() {
                            Some(f) => self.line(&format!("{{ {ct} vt_v = {v}; if ({f}) {df}(&{name}); {name} = vt_v; {f} = 1; }}")),
                            None => self.line(&format!("{{ {ct} vt_v = {v}; {df}(&{name}); {name} = vt_v; }}")),
                        }
                    } else {
                        let p = self.lvalue(place);
                        self.line(&format!("{{ {ct} vt_v = {v}; {ct} *vt_p = &{p}; {df}(vt_p); *vt_p = vt_v; }}"));
                    }
                } else if ty == VOID {
                    self.line(&format!("{v};"));
                } else {
                    let p = self.lvalue(place);
                    self.line(&format!("{p} = {v};"));
                }
            }
            StmtKind::OpAssign(op, place, value) => {
                let ty = self.t(place.ty);
                let vty = self.t(value.ty);
                let ct = self.g.cty(ty);
                let p = self.lvalue(place);
                let v = self.expr(value);
                let rhs = self.binop(*op, ty, vty, "(*vt_p)", &v);
                self.line(&format!("{{ {ct} *vt_p = &{p}; *vt_p = {rhs}; }}"));
            }
            StmtKind::Expr(e) => {
                let ty = self.t(e.ty);
                if self.g.p.needs_drop(ty) && !is_place(e) {
                    // A discarded owned value is dropped right away.
                    let v = self.expr(e);
                    let ct = self.g.cty(ty);
                    let df = self.g.drop_fn(ty);
                    self.line(&format!("{{ {ct} vt_v = {v}; {df}(&vt_v); }}"));
                } else {
                    let v = self.expr(e);
                    let statement_form =
                        (ty == VOID || ty == NEVER) && matches!(e.kind, ExprKind::Match(..) | ExprKind::Block(_)) && v.starts_with("({") && v.ends_with("})");
                    if statement_form {
                        // A `match` or block used as a statement: a plain C block, not a
                        // statement expression, so `break`/`continue` inside it are
                        // ordinary jumps (smaller C compilers such as wcc need this).
                        self.line(&v[1..v.len() - 1]);
                    } else if !v.is_empty() {
                        self.line(&format!("(void)({v});"));
                    }
                }
            }
            StmtKind::Return(v) => match v {
                Some(e) => {
                    let val = self.owned(e);
                    let et = self.t(e.ty);
                    if et == VOID {
                        self.line(&format!("{val};"));
                        self.emit_exits(0);
                        self.line("return;");
                        return;
                    }
                    let wrapped = match self.result_ty {
                        Some(rt) if et != rt => {
                            let rc = self.g.cty(rt);
                            format!("({rc}){{ .u.ok = {val}, .is_err = 0 }}")
                        }
                        _ => val,
                    };
                    self.line(&format!("vt_ret = {wrapped};"));
                    self.emit_exits(0);
                    self.line("return vt_ret;");
                }
                None => {
                    self.emit_exits(0);
                    if let Some(rt) = self.result_ty {
                        let rc = self.g.cty(rt);
                        self.line(&format!("return ({rc}){{ .is_err = 0 }};"));
                    } else {
                        self.line("return;");
                    }
                }
            },
            StmtKind::Fail(e) => {
                let v = self.owned(e);
                let rt = self.result_ty.expect("fail in a function without an error type");
                let rc = self.g.cty(rt);
                self.line(&format!("vt_ret = ({rc}){{ .u.err = {v}, .is_err = 1 }};"));
                self.emit_exits(0);
                self.line("return vt_ret;");
            }
            StmtKind::Yield(e) => {
                let idx = self.scopes.iter().rposition(|s| matches!(s.kind, SKind::Value { .. })).expect("yield outside a value block");
                let SKind::Value { res, end } = self.scopes[idx].kind.clone() else { unreachable!() };
                let v = self.owned(e);
                match res {
                    Some(r) => self.line(&format!("{r} = {v};")),
                    None => {
                        if !v.is_empty() {
                            self.line(&format!("(void)({v});"));
                        }
                    }
                }
                // Includes the value block's own scope: its locals end here too.
                self.emit_exits(idx);
                self.line(&format!("goto {end};"));
            }
            StmtKind::Break | StmtKind::Continue => {
                let idx = self.scopes.iter().rposition(|s| matches!(s.kind, SKind::Loop { .. })).expect("break outside a loop");
                let SKind::Loop { brk, cont } = self.scopes[idx].kind.clone() else { unreachable!() };
                self.emit_exits(idx + 1);
                let target = if matches!(s.kind, StmtKind::Break) { brk } else { cont };
                self.line(&format!("goto {target};"));
            }
            StmtKind::Defer(b) => {
                self.push_exit_current(Exit::Defer(b.clone()));
            }
            StmtKind::When(c, t, e) => {
                let cond = self.expr(c);
                self.line(&format!("if ({cond}) {{"));
                self.indent += 1;
                self.block_body(t, SKind::Block);
                self.indent -= 1;
                match e {
                    Some(e) => {
                        self.line("} else {");
                        self.indent += 1;
                        self.block_body(e, SKind::Block);
                        self.indent -= 1;
                        self.line("}");
                    }
                    None => self.line("}"),
                }
            }
            StmtKind::While(c, body, tactics) => {
                let brk = self.label("brk");
                let cont = self.label("cont");
                self.loop_pragmas(tactics, body, None);
                self.line("for (;;) {");
                self.indent += 1;
                let si = self.scopes.iter().rposition(|s| matches!(s.kind, SKind::Stmt)).unwrap_or(self.scopes.len() - 1);
                let before = self.scopes[si].exits.len();
                let cond = self.expr(c);
                // Temporaries of the condition belong to one iteration: drop the
                // previous iteration's before evaluating it again. (They stay
                // registered on the statement for `break`, `return` and the
                // final failed test.)
                let fresh: Vec<Exit> = self.scopes[si].exits[before..].to_vec();
                self.emit_scope_exits(&fresh);
                self.line(&format!("if (!({cond})) break;"));
                self.scopes.push(Scope { kind: SKind::Loop { brk: brk.clone(), cont: cont.clone() }, exits: Vec::new() });
                self.block(body);
                self.scopes.pop();
                self.line(&format!("{cont}: ;"));
                self.indent -= 1;
                self.line("}");
                self.line(&format!("{brk}: ;"));
            }
            StmtKind::Each { index, value, by_ref, iter, body, tactics } => self.each(*index, *value, *by_ref, iter, body, tactics),
            StmtKind::Claim(b) | StmtKind::Unsafe(b) | StmtKind::Block(b) => self.block(b),
            StmtKind::Region { body, output, tactics, reduction, .. } => {
                if tactics.contains(&TacticKind::Parallel) {
                    self.parallel_region(body, *output, *reduction);
                    return;
                }
                let end = self.label("region_end");
                let res = output.map(|o| self.names[o.0 as usize].clone());
                self.region_tactics.push(tactics.clone());
                let saved = self.reduction;
                if tactics.contains(&TacticKind::Reduce) {
                    self.reduction = *reduction;
                }
                self.line("{");
                self.indent += 1;
                self.block_body(body, SKind::Value { res, end: end.clone() });
                self.indent -= 1;
                self.line("}");
                self.line(&format!("{end}: ;"));
                self.reduction = saved;
                self.region_tactics.pop();
                if let Some(o) = output {
                    let ty = self.t(self.def.locals[o.0 as usize].ty);
                    if self.g.p.needs_drop(ty) {
                        let name = self.names[o.0 as usize].clone();
                        let flag = self.flags[o.0 as usize].clone();
                        if let Some(f) = &flag {
                            self.line(&format!("{f} = 1;"));
                        }
                        self.push_exit_current(Exit::Drop { lv: name, ty, flag });
                    }
                }
            }
            StmtKind::Assert(c, m, text) => {
                let cond = self.expr(c);
                let msg = match m {
                    Some(m) => self.expr(m),
                    None => "(vt_str){0, 0}".into(),
                };
                let t = c_string(text.as_bytes());
                self.line(&format!("if (!({cond})) vt_assert_fail({t}, {msg}, __FILE__, __LINE__);"));
            }
            StmtKind::Contract(c, text) => {
                let cond = self.expr(c);
                let t = c_string(text.as_bytes());
                self.line(&format!("if (!({cond})) vt_contract_fail({t}, __FILE__, __LINE__);"));
            }
        }
    }

    fn loop_pragmas(&mut self, own: &[TacticKind], body: &Block, canonical: Option<()>) {
        let mut tactics: Vec<TacticKind> = own.to_vec();
        if let Some(r) = self.region_tactics.last() {
            tactics.extend(r.iter().copied());
        }
        let breaks = contains_break(body);
        if tactics.contains(&TacticKind::Simd) && canonical.is_some() && !breaks {
            match self.reduction {
                Some((acc, op)) => {
                    let name = self.names[acc.0 as usize].clone();
                    let sym = match op {
                        ReduceOp::Add => "+",
                        ReduceOp::Mul => "*",
                        ReduceOp::And => "&",
                        ReduceOp::Or => "|",
                        ReduceOp::Xor => "^",
                        ReduceOp::Min => "min",
                        ReduceOp::Max => "max",
                    };
                    self.line(&format!("VT_PRAGMA(omp simd reduction({sym}:{name}))"));
                }
                None => self.line("VT_PRAGMA(omp simd)"),
            }
        } else if tactics.contains(&TacticKind::Reduce) && canonical.is_some() && !breaks {
            // `by reduce` alone permits reassociation of the accumulator.
            if let Some((acc, op)) = self.reduction {
                let name = self.names[acc.0 as usize].clone();
                let sym = match op {
                    ReduceOp::Add => "+",
                    ReduceOp::Mul => "*",
                    ReduceOp::And => "&",
                    ReduceOp::Or => "|",
                    ReduceOp::Xor => "^",
                    ReduceOp::Min => "min",
                    ReduceOp::Max => "max",
                };
                self.line(&format!("VT_PRAGMA(omp simd reduction({sym}:{name}))"));
            }
        }
        for t in &tactics {
            if let TacticKind::Unroll(n) = t {
                self.line(&format!("VT_PRAGMA(GCC unroll {n})"));
            }
        }
    }

    fn each(&mut self, index: Option<LocalId>, value: LocalId, by_ref: bool, iter: &IterKind, body: &Block, tactics: &[TacticKind]) {
        let brk = self.label("brk");
        let cont = self.label("cont");
        let vname = self.names[value.0 as usize].clone();
        let iname = index.map(|i| self.names[i.0 as usize].clone());
        let ix = self.g.fresh("ix");
        self.line("{");
        self.indent += 1;
        match iter {
            IterKind::Range { lo, hi, inclusive } => {
                let ty = self.t(lo.ty);
                let ct = self.g.cty(ty);
                let l = self.expr(lo);
                let h = self.expr(hi);
                let (lo_n, hi_n) = (self.g.fresh("lo"), self.g.fresh("hi"));
                self.line(&format!("{ct} {lo_n} = {l}, {hi_n} = {h};"));
                self.line(&format!("size_t {ix} = 0; (void){ix};"));
                let it = self.g.fresh("it");
                if *inclusive {
                    self.line(&format!("if ({lo_n} <= {hi_n}) for ({ct} {it} = {lo_n};; {it}++) {{"));
                } else {
                    // A single induction variable keeps the loop in canonical form for `omp simd`.
                    self.loop_pragmas(tactics, body, Some(()));
                    self.line(&format!("for ({ct} {it} = {lo_n}; {it} < {hi_n}; {it}++) {{"));
                }
                self.indent += 1;
                self.line(&format!("{vname} = {it};"));
                if let Some(i) = &iname {
                    if *inclusive {
                        self.line(&format!("{i} = {ix}++;"));
                    } else {
                        self.line(&format!("{i} = (size_t)({it} - {lo_n});"));
                    }
                }
                self.scopes.push(Scope { kind: SKind::Loop { brk: brk.clone(), cont: cont.clone() }, exits: Vec::new() });
                self.block(body);
                self.scopes.pop();
                self.line(&format!("{cont}: ;"));
                if *inclusive {
                    self.line(&format!("if ({it} == {hi_n}) break;"));
                }
                self.indent -= 1;
                self.line("}");
            }
            IterKind::Span(e) => {
                let ety = self.t(e.ty);
                let (base, len) = match self.g.p.types.kind(ety).clone() {
                    TyKind::Array(el, Len::Known(n)) => {
                        let ec = self.g.cty(el);
                        let p = self.addr_of(e);
                        let b = self.g.fresh("base");
                        self.line(&format!("{ec} *{b} = ({p})->v;"));
                        (b, n.to_string())
                    }
                    TyKind::Span(el) => {
                        let ec = self.g.cty(el);
                        let sc = self.g.cty(ety);
                        let v = self.borrowed(e);
                        let s = self.g.fresh("sp");
                        self.line(&format!("{sc} {s} = {v};"));
                        let b = self.g.fresh("base");
                        self.line(&format!("{ec} *{b} = {s}.ptr;"));
                        (b, format!("{s}.len"))
                    }
                    _ => ("0".to_string(), "0".to_string()),
                };
                let n = self.g.fresh("n");
                self.line(&format!("size_t {n} = {len};"));
                self.loop_pragmas(tactics, body, Some(()));
                self.line(&format!("for (size_t {ix} = 0; {ix} < {n}; {ix}++) {{"));
                self.indent += 1;
                if by_ref {
                    self.line(&format!("{vname} = &{base}[{ix}];"));
                } else {
                    self.line(&format!("{vname} = {base}[{ix}];"));
                }
                if let Some(i) = &iname {
                    self.line(&format!("{i} = {ix};"));
                }
                self.scopes.push(Scope { kind: SKind::Loop { brk: brk.clone(), cont: cont.clone() }, exits: Vec::new() });
                self.block(body);
                self.scopes.pop();
                self.line(&format!("{cont}: ;"));
                self.indent -= 1;
                self.line("}");
            }
            IterKind::Chars(e) => {
                let v = self.borrowed(e);
                let s = self.g.fresh("s");
                let pos = self.g.fresh("pos");
                self.line(&format!("vt_str {s} = {v}; size_t {pos} = 0, {ix} = 0; (void){ix};"));
                self.line(&format!("while ({pos} < {s}.len) {{"));
                self.indent += 1;
                self.line(&format!("{vname} = vt_utf8_next({s}, &{pos});"));
                if let Some(i) = &iname {
                    self.line(&format!("{i} = {ix};"));
                }
                self.scopes.push(Scope { kind: SKind::Loop { brk: brk.clone(), cont: cont.clone() }, exits: Vec::new() });
                self.block(body);
                self.scopes.pop();
                self.line(&format!("{cont}: ;"));
                self.line(&format!("{ix}++;"));
                self.indent -= 1;
                self.line("}");
            }
            IterKind::Iterator { value: it, next, gargs } => {
                let gargs: Vec<GArg> = gargs.iter().map(|a| self.garg(*a)).collect();
                let f = self.g.instance(*next, gargs);
                let ity = self.t(it.ty);
                let ic = self.g.cty(ity);
                let p = self.addr_of(it);
                let ip = self.g.fresh("iter");
                self.line(&format!("{ic} *{ip} = {p};"));
                let ret = self.g.p.funcs[next.0 as usize].ret;
                let sub = self.g.subst_for(*next, &self.g.p.method_gargs(*next, ity));
                let rt = self.g.p.types.subst(ret, &sub);
                let rc = self.g.cty(rt);
                let o = self.g.fresh("o");
                self.line(&format!("size_t {ix} = 0; (void){ix};"));
                self.line("for (;;) {");
                self.indent += 1;
                self.line(&format!("{rc} {o} = {f}({ip});"));
                self.line(&format!("if (!{o}.some) break;"));
                self.line(&format!("{vname} = {o}.value;"));
                if let Some(i) = &iname {
                    self.line(&format!("{i} = {ix};"));
                }
                // The produced value is owned by the loop body.
                let vty = self.t(self.def.locals[value.0 as usize].ty);
                let needs_drop = self.g.p.needs_drop(vty);
                self.scopes.push(Scope { kind: SKind::Loop { brk: brk.clone(), cont: cont.clone() }, exits: Vec::new() });
                if needs_drop {
                    let flag = self.flags[value.0 as usize].clone();
                    if let Some(f) = &flag {
                        self.line(&format!("{f} = 1;"));
                    }
                    self.scopes.push(Scope { kind: SKind::Block, exits: vec![Exit::Drop { lv: vname.clone(), ty: vty, flag }] });
                }
                self.block(body);
                if needs_drop {
                    let sc = self.scopes.pop().unwrap();
                    self.line(&format!("{cont}: ;"));
                    self.emit_scope_exits(&sc.exits);
                } else {
                    self.line(&format!("{cont}: ;"));
                }
                self.scopes.pop();
                self.line(&format!("{ix}++;"));
                self.indent -= 1;
                self.line("}");
            }
        }
        self.indent -= 1;
        self.line("}");
        self.line(&format!("{brk}: ;"));
    }

    /// `region ... by parallel`: the region's loop runs in chunks on worker
    /// threads. Statements before the loop run first; a validated reduction
    /// combines per-chunk accumulators in order.
    fn parallel_region(&mut self, body: &Block, output: Option<LocalId>, reduction: Option<(LocalId, ReduceOp)>) {
        let loop_index = body.stmts.iter().position(|s| matches!(s.kind, StmtKind::Each { .. })).unwrap();
        self.line("{");
        self.indent += 1;
        self.scopes.push(Scope { kind: SKind::Block, exits: Vec::new() });
        for s in &body.stmts[..loop_index] {
            self.scopes.push(Scope { kind: SKind::Stmt, exits: Vec::new() });
            self.stmt(s);
            let sc = self.scopes.pop().unwrap();
            self.emit_scope_exits(&sc.exits);
        }
        let StmtKind::Each { index, value, by_ref, iter, body: lbody, .. } = &body.stmts[loop_index].kind else { unreachable!() };
        // Captured locals: everything the loop body mentions that is declared outside it.
        let mut inner = HashSet::new();
        collect_declared(lbody, &mut inner);
        inner.insert(*value);
        if let Some(i) = index {
            inner.insert(*i);
        }
        let mut used = Vec::new();
        collect_used_block(lbody, &mut used);
        let captures: Vec<LocalId> = used.into_iter().filter(|l| !inner.contains(l)).collect();
        // Iteration space.
        let (count, base_decl, elem_access): (String, String, Box<dyn Fn(&str) -> String>);
        match iter {
            IterKind::Range { lo, hi, inclusive } => {
                let ty = self.t(lo.ty);
                let ct = self.g.cty(ty);
                let l = self.expr(lo);
                let h = self.expr(hi);
                let lo_n = self.g.fresh("lo");
                let hi_n = self.g.fresh("hi");
                self.line(&format!("{ct} {lo_n} = {l}, {hi_n} = {h};"));
                count = if *inclusive {
                    format!("({lo_n} <= {hi_n} ? (size_t)({hi_n} - {lo_n}) + 1 : 0)")
                } else {
                    format!("({lo_n} < {hi_n} ? (size_t)({hi_n} - {lo_n}) : 0)")
                };
                base_decl = format!("{ct} lo;");
                let ct2 = ct.clone();
                elem_access = Box::new(move |i: &str| format!("({ct2})(c->lo + ({ct2}){i})"));
                self.line(&format!("/* parallel range */ (void){hi_n};"));
                let ctx_lo = lo_n;
                self.par_emit(captures, *index, *value, *by_ref, lbody, output, reduction, count, base_decl, elem_access, format!("ctx.lo = {ctx_lo};"));
            }
            IterKind::Span(e) => {
                let ety = self.t(e.ty);
                let (el, setup, len) = match self.g.p.types.kind(ety).clone() {
                    TyKind::Array(el, Len::Known(n)) => {
                        let p = self.addr_of(e);
                        (el, format!("ctx.base = ({p})->v;"), n.to_string())
                    }
                    TyKind::Span(el) => {
                        let sc = self.g.cty(ety);
                        let v = self.borrowed(e);
                        let s = self.g.fresh("sp");
                        self.line(&format!("{sc} {s} = {v};"));
                        (el, format!("ctx.base = {s}.ptr;"), format!("{s}.len"))
                    }
                    _ => unreachable!(),
                };
                let ec = self.g.cty(el);
                let n = self.g.fresh("n");
                self.line(&format!("size_t {n} = {len};"));
                count = n;
                base_decl = format!("{ec} *base;");
                let by_ref = *by_ref;
                elem_access = Box::new(move |i: &str| if by_ref { format!("&c->base[{i}]") } else { format!("c->base[{i}]") });
                self.par_emit(captures, *index, *value, by_ref, lbody, output, reduction, count, base_decl, elem_access, setup);
            }
            _ => unreachable!("checked by the region validator"),
        }
        for s in &body.stmts[loop_index + 1..] {
            if let StmtKind::Yield(e) = &s.kind {
                if let Some(o) = output {
                    let v = self.owned(e);
                    let on = self.names[o.0 as usize].clone();
                    self.line(&format!("{on} = {v};"));
                }
            } else {
                self.scopes.push(Scope { kind: SKind::Stmt, exits: Vec::new() });
                self.stmt(s);
                let sc = self.scopes.pop().unwrap();
                self.emit_scope_exits(&sc.exits);
            }
        }
        let sc = self.scopes.pop().unwrap();
        self.emit_scope_exits(&sc.exits);
        self.indent -= 1;
        self.line("}");
    }

    #[allow(clippy::too_many_arguments)]
    fn par_emit(
        &mut self,
        captures: Vec<LocalId>,
        index: Option<LocalId>,
        value: LocalId,
        _by_ref: bool,
        lbody: &Block,
        _output: Option<LocalId>,
        reduction: Option<(LocalId, ReduceOp)>,
        count: String,
        base_decl: String,
        elem: Box<dyn Fn(&str) -> String>,
        setup: String,
    ) {
        let id = self.g.fresh("par");
        let ctx_ty = format!("vt_{id}_ctx");
        // Context: captured locals by pointer, the iteration base, partial results.
        let mut fields = vec![base_decl];
        for l in &captures {
            let ty = self.t(self.def.locals[l.0 as usize].ty);
            let ct = self.g.cty(ty);
            fields.push(format!("{ct} *c{};", l.0));
        }
        let acc_info = reduction.map(|(acc, op)| {
            let ty = self.t(self.def.locals[acc.0 as usize].ty);
            (acc, op, ty, self.g.cty(ty))
        });
        if let Some((_, _, _, ac)) = &acc_info {
            fields.push(format!("{ac} *partials;"));
        }
        let _ = writeln!(self.g.types_out, "typedef struct {ctx_ty} {{ {} }} {ctx_ty};", fields.join(" "));
        // The worker function.
        let worker = format!("vt_{id}_run");
        let mut sub = FnGen::new(self.g, self.def.clone(), self.subst.clone());
        sub.file_path = self.file_path.clone();
        sub.names = self.names.clone();
        sub.flags = vec![None; self.flags.len()];
        for l in &captures {
            sub.names[l.0 as usize] = format!("(*c->c{})", l.0);
        }
        // Locals declared inside the loop get their own declarations in the worker.
        let mut inner = HashSet::new();
        collect_declared(lbody, &mut inner);
        inner.insert(value);
        if let Some(i) = index {
            inner.insert(i);
        }
        let mut inner: Vec<LocalId> = inner.into_iter().collect();
        inner.sort();
        for l in &inner {
            let ty = sub.t(sub.def.locals[l.0 as usize].ty);
            let ct = sub.g.cty(ty);
            let n = sub.names[l.0 as usize].clone();
            sub.decl(format!("{ct} {n};"));
        }
        if let Some((acc, _, _, ac)) = &acc_info {
            sub.names[acc.0 as usize] = "vt_acc".into();
            sub.decl(format!("{ac} vt_acc = c->partials[worker];"));
        }
        sub.scopes.push(Scope { kind: SKind::Func, exits: Vec::new() });
        sub.indent = 1;
        let vname = sub.names[value.0 as usize].clone();
        let brk = sub.label("brk");
        let cont = sub.label("cont");
        sub.line("for (size_t vt_i = lo; vt_i < hi; vt_i++) {");
        sub.indent += 1;
        let access = elem("vt_i");
        sub.line(&format!("{vname} = {access};"));
        if let Some(i) = index {
            let iname = sub.names[i.0 as usize].clone();
            sub.line(&format!("{iname} = vt_i;"));
        }
        sub.scopes.push(Scope { kind: SKind::Loop { brk: brk.clone(), cont: cont.clone() }, exits: Vec::new() });
        sub.block(lbody);
        sub.scopes.pop();
        sub.line(&format!("{cont}: ;"));
        sub.indent -= 1;
        sub.line("}");
        sub.line(&format!("{brk}: ;"));
        if acc_info.is_some() {
            sub.line("c->partials[worker] = vt_acc;");
        }
        let FnGen { decls, out, .. } = sub;
        let _ = writeln!(self.g.protos_out, "static void {worker}(void *ctx, size_t lo, size_t hi, size_t worker);");
        let _ = writeln!(
            self.g.funcs_out,
            "static void {worker}(void *ctx, size_t lo, size_t hi, size_t worker) {{\n    {ctx_ty} *c = ({ctx_ty}*)ctx; (void)c; (void)worker;\n{decls}{out}}}\n"
        );
        // The call site.
        self.line(&format!("{ctx_ty} ctx;"));
        self.line(&setup);
        for l in &captures {
            let n = self.names[l.0 as usize].clone();
            self.line(&format!("ctx.c{} = &{n};", l.0));
        }
        let workers = self.g.fresh("nw");
        self.line(&format!("size_t {workers} = vt_parallel_workers({count});"));
        if let Some((acc, op, ty, ac)) = &acc_info {
            let an = self.names[acc.0 as usize].clone();
            let identity = reduce_identity(*op, self.g.p.types.kind(*ty));
            self.line(&format!("{ac} vt_parts[VT_MAX_WORKERS];"));
            self.line(&format!("for (size_t w = 0; w < {workers}; w++) vt_parts[w] = {identity};"));
            self.line("ctx.partials = vt_parts;");
            self.line(&format!("vt_parallel_for({count}, {workers}, {worker}, &ctx);"));
            // Combine in worker order.
            let is_float = self.g.p.types.is_float(*ty);
            for_combine(self, &an, *op, is_float, *ty, &workers);
        } else {
            self.line(&format!("vt_parallel_for({count}, {workers}, {worker}, &ctx);"));
        }
    }

    // ----- expressions ---------------------------------------------------------

    fn garg(&mut self, a: GArg) -> GArg {
        match a {
            GArg::Ty(t) => GArg::Ty(self.t(t)),
            GArg::ConstParam(p) => self.subst.get(&p).copied().unwrap_or(a),
            other => other,
        }
    }

    /// An expression whose value is consumed (moved into its destination).
    fn owned(&mut self, e: &Expr) -> String {
        self.expr(e)
    }

    /// For `x = match ...` and `x = [ ... ]` (also `ask ... else`): emits the
    /// block as plain statements and returns the variable holding its result,
    /// instead of a statement expression. The same behaviour, but `break` and
    /// `continue` inside are ordinary jumps (smaller C compilers such as wcc
    /// cannot jump out of a statement expression).
    fn hoist_value_block(&mut self, e: &Expr, v: String) -> String {
        if !matches!(e.kind, ExprKind::Match(..) | ExprKind::Block(_)) {
            return v;
        }
        // Both are generated as `({ <statements> <label>: ; <result>; })`.
        let Some(inner) = v.strip_prefix("({").and_then(|x| x.strip_suffix("; })")) else { return v };
        let Some((code, result)) = inner.rsplit_once(' ') else { return v };
        if result.is_empty() || !result.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || !code.trim_end().ends_with(": ;") {
            return v;
        }
        self.line(&format!("{{{code}}}"));
        result.to_string()
    }

    /// An expression that is only read. Fresh owned values become temporaries
    /// dropped at the end of the statement.
    fn borrowed(&mut self, e: &Expr) -> String {
        let ty = self.t(e.ty);
        if self.g.p.needs_drop(ty) && !is_place(e) && !matches!(e.kind, ExprKind::Move(_)) {
            let v = self.expr(e);
            let t = self.temp(ty);
            let f = format!("{t}_f");
            self.decl(format!("bool {f} = 0;"));
            self.push_temp_exit(t.clone(), ty, f.clone());
            return format!("({t} = {v}, {f} = 1, {t})");
        }
        self.expr(e)
    }

    /// A pointer to the value of `e`; places are addressed directly.
    fn addr_of(&mut self, e: &Expr) -> String {
        if is_place(e) {
            let p = self.lvalue(e);
            return format!("(&{p})");
        }
        let ty = self.t(e.ty);
        if self.g.p.needs_drop(ty) && !matches!(e.kind, ExprKind::Move(_)) {
            let v = self.expr(e);
            let t = self.temp(ty);
            let f = format!("{t}_f");
            self.decl(format!("bool {f} = 0;"));
            self.push_temp_exit(t.clone(), ty, f.clone());
            return format!("({t} = {v}, {f} = 1, &{t})");
        }
        let v = self.expr(e);
        let t = self.temp(ty);
        format!("({t} = {v}, &{t})")
    }

    fn lvalue(&mut self, e: &Expr) -> String {
        self.expr(e)
    }

    fn local_name(&self, l: LocalId) -> String {
        self.names[l.0 as usize].clone()
    }

    pub(crate) fn expr(&mut self, e: &Expr) -> String {
        let ty = self.t(e.ty);
        match &e.kind {
            ExprKind::Int(v) => match self.g.p.types.kind(ty).clone() {
                TyKind::Int(it) => format!("(({}){})", int_ctype(it), int_literal(*v, it)),
                TyKind::Float(_) | TyKind::FloatLit => float_literal(*v as f64),
                TyKind::Char => format!("{v}u"),
                _ => format!("{v}LL"),
            },
            ExprKind::Float(f) => {
                if ty == F32 {
                    format!("{}f", float_literal(*f))
                } else {
                    float_literal(*f)
                }
            }
            ExprKind::Bool(b) => (if *b { "true" } else { "false" }).into(),
            ExprKind::Char(c) => format!("((uint32_t){c}u)"),
            ExprKind::Str(s) => format!("((vt_str){{ (const uint8_t*){}, {} }})", c_string(s), s.len()),
            ExprKind::None => {
                let ct = self.g.cty(ty);
                format!("(({ct}){{ .some = 0 }})")
            }
            ExprKind::Null => {
                let ct = self.g.cty(ty);
                format!("(({ct})0)")
            }
            ExprKind::Void => "((vt_unit){0})".into(),
            ExprKind::Local(l) => self.local_name(*l),
            ExprKind::Move(l) => {
                let n = self.local_name(*l);
                match self.flags[l.0 as usize].clone() {
                    Some(f) => format!("({f} = 0, {n})"),
                    None => n,
                }
            }
            ExprKind::Global(g) => self.g.global(*g),
            ExprKind::Func(f, gargs) => {
                let gargs: Vec<GArg> = gargs.iter().map(|a| self.garg(*a)).collect();
                self.g.instance(*f, gargs)
            }
            ExprKind::ConstParam(p) => match self.subst.get(p) {
                Some(GArg::Const(v)) => match self.g.p.types.kind(ty).clone() {
                    TyKind::Int(it) => format!("(({}){})", int_ctype(it), int_literal(*v, it)),
                    _ => format!("{v}"),
                },
                _ => "0".into(),
            },
            ExprKind::Field(b, i) => {
                let base = self.borrowed(b);
                format!("{base}.f{i}")
            }
            ExprKind::Component(b, i) => {
                let base = self.borrowed(b);
                format!("{base}.c{i}")
            }
            ExprKind::VariantField(b, v, f) => {
                let base = self.borrowed(b);
                format!("{base}.u.v{v}.f{f}")
            }
            ExprKind::Index(b, i) => {
                let bty = self.t(b.ty);
                let idx = self.expr(i);
                match self.g.p.types.kind(bty).clone() {
                    TyKind::Array(_, Len::Known(n)) => {
                        let base = self.borrowed(b);
                        format!("{base}.v[vt_bounds((size_t)({idx}), {n}, __FILE__, __LINE__)]")
                    }
                    TyKind::Span(_) => {
                        let base = self.borrowed(b);
                        format!("(*VT_SPAN_AT({base}, (size_t)({idx})))")
                    }
                    _ => "0".into(),
                }
            }
            ExprKind::PtrIndex(b, i) => {
                let base = self.expr(b);
                let idx = self.expr(i);
                format!("{base}[{idx}]")
            }
            ExprKind::StrIndex(b, i) => {
                let base = self.borrowed(b);
                let idx = self.expr(i);
                format!("(*VT_SPAN_AT({base}, (size_t)({idx})))")
            }
            ExprKind::Slice { base, lo, hi, inclusive } => {
                let bty = self.t(base.ty);
                let rc = self.g.cty(ty);
                let lo_s = match lo {
                    Some(l) => self.expr(l),
                    None => "0".into(),
                };
                let (ptr, len) = match self.g.p.types.kind(bty).clone() {
                    TyKind::Array(_, Len::Known(n)) => {
                        let p = self.addr_of(base);
                        (format!("({p})->v"), n.to_string())
                    }
                    _ => {
                        let v = self.borrowed(base);
                        let s = self.g.fresh("sl");
                        let bc = self.g.cty(bty);
                        self.decl(format!("{bc} {s};"));
                        (format!("({s} = {v}).ptr"), format!("{s}.len"))
                    }
                };
                let hi_s = match hi {
                    Some(h) => {
                        let h = self.expr(h);
                        if *inclusive { format!("((size_t)({h}) + 1)") } else { format!("(size_t)({h})") }
                    }
                    None => len.clone(),
                };
                let is_str = bty == STR;
                let ptr_n = self.g.fresh("p");
                let lo_n = self.g.fresh("a");
                let hi_n = self.g.fresh("b");
                let check = if is_str { "vt_check_str_slice" } else { "vt_check_slice" };
                // The pointer type, written out (some C compilers get `__typeof__(&a[0])` wrong).
                let pty = match self.g.p.types.kind(ty).clone() {
                    TyKind::Span(e) => format!("{} *", self.g.cty(e)),
                    _ => "const uint8_t *".to_string(),
                };
                // `ptr` must be evaluated before `len` (it may assign the temporary that `len` reads).
                format!(
                    "({{ {pty}{ptr_n} = {ptr}; size_t {lo_n} = (size_t)({lo_s}), {hi_n} = {hi_s}; {check}((const uint8_t*){ptr_n}, {lo_n}, {hi_n}, {len}, __FILE__, __LINE__); ({rc}){{ {ptr_n} + {lo_n}, {hi_n} - {lo_n} }}; }})"
                )
            }
            ExprKind::Deref(b) => {
                let v = self.expr(b);
                format!("(*{v})")
            }
            ExprKind::RefOf(b) => {
                let v = self.lvalue(b);
                format!("(&{v})")
            }
            ExprKind::ArrayToSpan(b) => {
                let bty = self.t(b.ty);
                let rc = self.g.cty(ty);
                let n = match self.g.p.types.kind(bty) {
                    TyKind::Array(_, Len::Known(n)) => *n,
                    _ => 0,
                };
                let p = self.addr_of(b);
                format!("(({rc}){{ ({p})->v, {n} }})")
            }
            ExprKind::Call { func, gargs, args } => self.call(*func, gargs, args),
            ExprKind::CallIface { iface, method, self_ty, iface_args, args } => {
                let st = self.t(*self_ty);
                let mid = self.g.p.ifaces[iface.0 as usize].methods[*method as usize];
                let extra: Vec<GArg> = iface_args.iter().map(|a| self.garg(*a)).collect();
                let (target, gargs) = self.g.resolve_iface_method(*iface, mid, st, &[]);
                let _ = extra;
                self.call_resolved(target, gargs, args)
            }
            ExprKind::CallDyn { iface, method, args } => {
                let mid = self.g.p.ifaces[iface.0 as usize].methods[*method as usize];
                let mname = sanitize(&self.g.p.funcs[mid.0 as usize].name);
                let d = self.borrowed(&args[0]);
                let dn = self.g.fresh("d");
                let dty = self.t(args[0].ty);
                let dc = self.g.cty(dty);
                let md = self.g.p.funcs[mid.0 as usize].clone();
                let mut rest = Vec::new();
                for (i, a) in args[1..].iter().enumerate() {
                    let prm = &md.params[i];
                    let pty = self.t(a.ty);
                    let s = match self.g.pass_of(prm.mode, pty) {
                        Pass::Ptr => self.addr_of(a),
                        Pass::Value => {
                            if prm.mode == ParamMode::Own {
                                self.owned(a)
                            } else {
                                self.borrowed(a)
                            }
                        }
                    };
                    rest.push(s);
                }
                let extra = if rest.is_empty() { String::new() } else { format!(", {}", rest.join(", ")) };
                format!("({{ {dc} {dn} = {d}; {dn}.vt->{mname}({dn}.data{extra}); }})")
            }
            ExprKind::CallPtr(f, args) => {
                let fv = self.expr(f);
                let a: Vec<String> = args.iter().map(|x| self.borrowed(x)).collect();
                format!("{fv}({})", a.join(", "))
            }
            ExprKind::Builtin(b, args) => self.builtin(*b, args, ty),
            ExprKind::Unary(op, x) => {
                let xt = self.t(x.ty);
                let v = self.expr(x);
                match op {
                    UnOp::Not => format!("(!{v})"),
                    UnOp::Neg => match self.g.p.types.kind(xt).clone() {
                        TyKind::Int(it) => format!("vt_neg_{}({v}, __FILE__, __LINE__)", int_suffix(it)),
                        _ => format!("(-{v})"),
                    },
                    UnOp::BitNot => {
                        let ct = self.g.cty(xt);
                        format!("(({ct})~{v})")
                    }
                }
            }
            ExprKind::Binary(op, a, b) => {
                let at = self.t(a.ty);
                let bt = self.t(b.ty);
                if matches!(op, BinOp::And | BinOp::Or) {
                    let l = self.expr(a);
                    let r = self.expr(b);
                    return format!("({l} {} {r})", if *op == BinOp::And { "&&" } else { "||" });
                }
                let l = self.borrowed(a);
                let r = self.borrowed(b);
                self.binop(*op, at, bt, &l, &r)
            }
            ExprKind::Cast(x, kind) => self.cast(x, *kind, ty),
            ExprKind::Widen(x) => {
                let ct = self.g.cty(ty);
                let v = self.expr(x);
                format!("(({ct}){v})")
            }
            ExprKind::WrapSome(x) => {
                let ct = self.g.cty(ty);
                let xt = self.t(x.ty);
                if xt == VOID {
                    let v = self.expr(x);
                    return format!("({{ (void)({v}); ({ct}){{ .some = 1 }}; }})");
                }
                let v = self.owned(x);
                format!("(({ct}){{ .value = {v}, .some = 1 }})")
            }
            ExprKind::WrapOk(x) => {
                let ct = self.g.cty(ty);
                let xt = self.t(x.ty);
                if xt == VOID {
                    let v = self.expr(x);
                    return format!("({{ (void)({v}); ({ct}){{ .is_err = 0 }}; }})");
                }
                let v = self.owned(x);
                format!("(({ct}){{ .u.ok = {v}, .is_err = 0 }})")
            }
            ExprKind::WrapErr(x) => {
                let ct = self.g.cty(ty);
                let v = self.owned(x);
                format!("(({ct}){{ .u.err = {v}, .is_err = 1 }})")
            }
            ExprKind::Struct { fields, components, .. } => {
                let ct = self.g.cty(ty);
                let mut parts = Vec::new();
                for (i, c) in components.iter().enumerate() {
                    let v = self.owned(c);
                    parts.push(format!(".c{i} = {v}"));
                }
                for (i, f) in fields.iter().enumerate() {
                    let ft = self.t(f.ty);
                    if ft == VOID {
                        continue;
                    }
                    let v = self.owned(f);
                    parts.push(format!(".f{i} = {v}"));
                }
                if parts.is_empty() { format!("(({ct}){{0}})") } else { format!("(({ct}){{ {} }})", parts.join(", ")) }
            }
            ExprKind::Variant { adt, variant, fields, .. } => {
                let ct = self.g.cty(ty);
                let def = &self.g.p.adts[adt.0 as usize];
                match def.kind {
                    AdtKind::Enum { has_payload: false, .. } => {
                        let v = def.variants[*variant as usize].value;
                        format!("(({ct}){v})")
                    }
                    _ => {
                        if fields.is_empty() {
                            format!("(({ct}){{ .tag = {variant} }})")
                        } else {
                            let parts: Vec<String> = fields
                                .iter()
                                .enumerate()
                                .map(|(i, f)| {
                                    let v = self.owned(f);
                                    format!(".f{i} = {v}")
                                })
                                .collect();
                            format!("(({ct}){{ .tag = {variant}, .u.v{variant} = {{ {} }} }})", parts.join(", "))
                        }
                    }
                }
            }
            ExprKind::Array(items) => {
                let ct = self.g.cty(ty);
                let parts: Vec<String> = items.iter().map(|x| self.owned(x)).collect();
                if parts.is_empty() { format!("(({ct}){{0}})") } else { format!("(({ct}){{ {{ {} }} }})", parts.join(", ")) }
            }
            ExprKind::ArrayRepeat(x, n) => {
                let ct = self.g.cty(ty);
                let xt = self.t(x.ty);
                let xc = self.g.cty(xt);
                let v = self.expr(x);
                let (a, val) = (self.g.fresh("ar"), self.g.fresh("rv"));
                format!("({{ {ct} {a}; {xc} {val} = {v}; for (size_t vt_k = 0; vt_k < {n}; vt_k++) {a}.v[vt_k] = {val}; {a}; }})")
            }
            ExprKind::Match(scrut, arms) => self.match_expr(scrut, arms, ty),
            ExprKind::Is(x, pat) => {
                let xt = self.t(x.ty);
                let xc = self.g.cty(xt);
                let p = self.addr_of(x);
                let sp = self.g.fresh("sp");
                self.decl(format!("{xc} *{sp};"));
                let path = format!("(*{sp})");
                let test = self.pat_test(pat, &path, xt);
                let mut binds = Vec::new();
                self.pat_binds(pat, &path, xt, &mut binds);
                let b = if binds.is_empty() { String::new() } else { format!(" && ({}, 1)", binds.join(", ")) };
                format!("(({sp} = {p}), ({test}){b})")
            }
            ExprKind::Try(x) => {
                let xt = self.t(x.ty);
                let xc = self.g.cty(xt);
                let v = self.owned(x);
                let r = self.g.fresh("tr");
                let cleanup = self.exits_code(0);
                match self.g.p.types.kind(xt).clone() {
                    TyKind::Result(..) => {
                        let rt = self.result_ty.expect("try in a function that cannot fail");
                        let rc = self.g.cty(rt);
                        let ok = if ty == VOID { "(void)0".to_string() } else { format!("{r}.u.ok") };
                        format!(
                            "({{ {xc} {r} = {v}; if ({r}.is_err) {{ vt_ret = ({rc}){{ .u.err = {r}.u.err, .is_err = 1 }}; {cleanup} return vt_ret; }} {ok}; }})"
                        )
                    }
                    TyKind::Optional(_) => {
                        let rc = self.ret_cty.clone();
                        format!("({{ {xc} {r} = {v}; if (!{r}.some) {{ {cleanup} return ({rc}){{ .some = 0 }}; }} {r}.value; }})")
                    }
                    _ => v,
                }
            }
            ExprKind::Coalesce(a, b) => {
                let at = self.t(a.ty);
                let ac = self.g.cty(at);
                let av = self.owned(a);
                let bv = self.owned(b);
                let o = self.g.fresh("co");
                format!("({{ {ac} {o} = {av}; {o}.some ? {o}.value : {bv}; }})")
            }
            ExprKind::StrConcat(a, b) => {
                let f = self.g.p.lang.string_concat.expect("string concatenation needs std.core.concat");
                let name = self.g.instance(f, Vec::new());
                let l = self.borrowed(a);
                let r = self.borrowed(b);
                format!("{name}({l}, {r})")
            }
            ExprKind::Spawn { func, gargs, args } => self.spawn(*func, gargs, args),
            ExprKind::Await(t) => {
                let tv = if is_place(t) { self.lvalue(t) } else { self.expr(t) };
                let tn = self.g.fresh("task");
                let reset = if is_place(t) { format!("{tv} = 0;") } else { String::new() };
                if ty == VOID {
                    format!("({{ vt_task *{tn} = {tv}; {reset} vt_task_join({tn}); vt_task_free({tn}); }})")
                } else {
                    let rc = self.g.cty(ty);
                    let rn = self.g.fresh("res");
                    format!("({{ vt_task *{tn} = {tv}; {reset} vt_task_join({tn}); {rc} {rn} = *({rc}*)vt_task_result({tn}); vt_task_free({tn}); {rn}; }})")
                }
            }
            ExprKind::Block(b) => {
                let end = self.label("blk_end");
                let res = if ty == VOID || ty == NEVER { None } else { Some(self.temp(ty)) };
                let saved = std::mem::take(&mut self.out);
                let saved_indent = self.indent;
                self.indent = 0;
                self.block_body(b, SKind::Value { res: res.clone(), end: end.clone() });
                let code = format!("\n{}", std::mem::replace(&mut self.out, saved));
                self.indent = saved_indent;
                match res {
                    Some(r) => format!("({{ {code} {end}: ; {r}; }})"),
                    None => format!("({{ {code} {end}: ; }})"),
                }
            }
            ExprKind::ToDyn(x, iface, cty) => {
                let concrete = self.t(*cty);
                let vt = self.g.vtable(*iface, concrete);
                let dc = self.g.cty(ty);
                let p = self.addr_of(x);
                format!("(({dc}){{ .data = (void*){p}, .vt = &{vt} }})")
            }
        }
    }

    fn binop(&mut self, op: BinOp, at: TyId, bt: TyId, l: &str, r: &str) -> String {
        let kind = self.g.p.types.kind(at).clone();
        match kind {
            TyKind::Int(it) => {
                let s = int_suffix(it);
                let ct = int_ctype(it);
                match op {
                    BinOp::Add => format!("vt_add_{s}({l}, {r}, __FILE__, __LINE__)"),
                    BinOp::Sub => format!("vt_sub_{s}({l}, {r}, __FILE__, __LINE__)"),
                    BinOp::Mul => format!("vt_mul_{s}({l}, {r}, __FILE__, __LINE__)"),
                    BinOp::Div => format!("vt_div_{s}({l}, {r}, __FILE__, __LINE__)"),
                    BinOp::Rem => format!("vt_rem_{s}({l}, {r}, __FILE__, __LINE__)"),
                    BinOp::AddWrap => format!("vt_addw_{s}({l}, {r})"),
                    BinOp::SubWrap => format!("vt_subw_{s}({l}, {r})"),
                    BinOp::MulWrap => format!("vt_mulw_{s}({l}, {r})"),
                    BinOp::BitAnd => format!("(({ct})({l} & {r}))"),
                    BinOp::BitOr => format!("(({ct})({l} | {r}))"),
                    BinOp::BitXor => format!("(({ct})({l} ^ {r}))"),
                    BinOp::Shl => format!("vt_shl_{s}({l}, (uint64_t)({r}), __FILE__, __LINE__)"),
                    BinOp::Shr => format!("vt_shr_{s}({l}, (uint64_t)({r}), __FILE__, __LINE__)"),
                    _ => format!("({l} {} {r})", op.symbol()),
                }
            }
            TyKind::FloatLit => match op {
                BinOp::Rem => format!("fmod({l}, {r})"),
                _ => format!("({l} {} {r})", op.symbol()),
            },
            TyKind::Float(f) => match op {
                BinOp::Rem => {
                    if f == FloatTy::F32 {
                        format!("fmodf({l}, {r})")
                    } else {
                        format!("fmod({l}, {r})")
                    }
                }
                _ => format!("({l} {} {r})", op.symbol()),
            },
            TyKind::Str => match op {
                BinOp::Eq => format!("vt_str_eq({l}, {r})"),
                BinOp::Ne => format!("(!vt_str_eq({l}, {r}))"),
                _ => format!("(vt_str_cmp({l}, {r}) {} 0)", op.symbol()),
            },
            TyKind::Bool => match op {
                BinOp::BitAnd => format!("({l} & {r})"),
                BinOp::BitOr => format!("({l} | {r})"),
                BinOp::BitXor => format!("({l} ^ {r})"),
                _ => format!("({l} {} {r})", op.symbol()),
            },
            _ => {
                let _ = bt;
                format!("({l} {} {r})", op.symbol())
            }
        }
    }

    fn cast(&mut self, x: &Expr, kind: CastKind, ty: TyId) -> String {
        let xt = self.t(x.ty);
        let v = self.expr(x);
        let ct = self.g.cty(ty);
        let to_int = self.g.p.types.as_int(ty);
        match kind {
            CastKind::Int | CastKind::CharToInt | CastKind::EnumToInt => {
                let from = match self.g.p.types.kind(xt) {
                    TyKind::Int(i) => Some((IntTy::min(*i), IntTy::max(*i))),
                    TyKind::Char => Some((0, 0x10FFFF)),
                    _ => None,
                };
                match (from, to_int) {
                    (Some((fmin, fmax)), Some(t)) if fmin >= t.min() && fmax <= t.max() => format!("(({ct}){v})"),
                    // An unsigned source only needs the upper bound (every target allows 0).
                    (Some((fmin, _)), Some(t)) if fmin >= 0 => {
                        format!("(({ct})vt_range_u((uint64_t)({v}), {}, __FILE__, __LINE__))", int_lit(t.max().min(u64::MAX as i128)))
                    }
                    // A signed source fits in 64 bits, so the bounds can be clamped to i64.
                    (_, Some(t)) => format!(
                        "(({ct})vt_range_s((int64_t)({v}), {}, {}, __FILE__, __LINE__))",
                        int_lit(t.min().max(i64::MIN as i128)),
                        int_lit(t.max().min(i64::MAX as i128))
                    ),
                    _ => format!("(({ct}){v})"),
                }
            }
            CastKind::IntWrap | CastKind::BoolToInt | CastKind::IntToFloat | CastKind::Float | CastKind::Ptr => format!("(({ct}){v})"),
            CastKind::FloatToInt => {
                let t = to_int.unwrap_or(IntTy::I64);
                let f = if t.min() < 0 { "vt_float_to_s" } else { "vt_float_to_u" };
                format!("(({ct}){f}((double)({v}), {}, {}, __FILE__, __LINE__))", float_bound(t.min(), true), float_bound(t.max(), false))
            }
            CastKind::IntToChar => format!("vt_int_to_char((int64_t)({v}), __FILE__, __LINE__)"),
            CastKind::Distinct => v,
        }
    }

    fn builtin(&mut self, b: Builtin, args: &[Expr], ty: TyId) -> String {
        match b {
            Builtin::SizeOf(t) | Builtin::AlignOf(t) => {
                let t = self.t(t);
                let l = crate::sema::layout::layout_of(self.g.p, t).map_or((0, 1), |l| (l.size, l.align));
                let v = if matches!(b, Builtin::SizeOf(_)) { l.0 } else { l.1 };
                format!("((size_t){v})")
            }
            Builtin::Len => {
                let at = self.t(args[0].ty);
                match self.g.p.types.kind(at).clone() {
                    TyKind::Array(_, Len::Known(n)) => format!("((size_t){n})"),
                    _ => {
                        let v = self.borrowed(&args[0]);
                        format!("({v}).len")
                    }
                }
            }
            Builtin::AsPtr => {
                let at = self.t(args[0].ty);
                let rc = self.g.cty(ty);
                match self.g.p.types.kind(at).clone() {
                    TyKind::Array(..) => {
                        let p = self.addr_of(&args[0]);
                        format!("(({rc})({p})->v)")
                    }
                    _ => {
                        let v = self.borrowed(&args[0]);
                        format!("(({rc})({v}).ptr)")
                    }
                }
            }
            Builtin::Unwrap => {
                let at = self.t(args[0].ty);
                let ac = self.g.cty(at);
                // A fresh owned value hands its payload to the result of
                // `unwrap`, so it must not also be dropped as a temporary.
                let v = if is_place(&args[0]) { self.borrowed(&args[0]) } else { self.owned(&args[0]) };
                let o = self.g.fresh("u");
                match self.g.p.types.kind(at).clone() {
                    TyKind::Optional(_) => {
                        format!("({{ {ac} {o} = {v}; if (!{o}.some) vt_panic_cstr(\"unwrap of `none`\", __FILE__, __LINE__); {o}.value; }})")
                    }
                    _ => format!("({{ {ac} {o} = {v}; if ({o}.is_err) vt_panic_cstr(\"unwrap of an error result\", __FILE__, __LINE__); {o}.u.ok; }})"),
                }
            }
            Builtin::IsSome | Builtin::IsNone => {
                let v = self.borrowed(&args[0]);
                if b == Builtin::IsSome { format!("({v}).some") } else { format!("(!({v}).some)") }
            }
            Builtin::IsOk | Builtin::IsErr => {
                let v = self.borrowed(&args[0]);
                if b == Builtin::IsErr { format!("({v}).is_err") } else { format!("(!({v}).is_err)") }
            }
            Builtin::SpanFromRaw => {
                let rc = self.g.cty(ty);
                let p = self.expr(&args[0]);
                let n = self.expr(&args[1]);
                format!("(({rc}){{ {p}, {n} }})")
            }
            Builtin::StrFromRaw => {
                let p = self.expr(&args[0]);
                let n = self.expr(&args[1]);
                format!("((vt_str){{ (const uint8_t*)({p}), {n} }})")
            }
            Builtin::PtrOffset => {
                let p = self.expr(&args[0]);
                let n = self.expr(&args[1]);
                format!("({p} + ({n}))")
            }
            Builtin::PtrIsNull => {
                let p = self.expr(&args[0]);
                format!("({p} == 0)")
            }
            Builtin::Addr => {
                let p = self.lvalue(&args[0]);
                format!("(&{p})")
            }
            Builtin::Panic => {
                let m = self.expr(&args[0]);
                format!("vt_panic_str({m}, __FILE__, __LINE__)")
            }
            Builtin::StrBytes => {
                let rc = self.g.cty(ty);
                let v = self.borrowed(&args[0]);
                let s = self.g.fresh("s");
                format!("({{ vt_str {s} = {v}; ({rc}){{ (uint8_t*){s}.ptr, {s}.len }}; }})")
            }
            Builtin::StrFromBytes => {
                let rc = self.g.cty(ty);
                let at = self.t(args[0].ty);
                let ac = self.g.cty(at);
                let v = self.borrowed(&args[0]);
                let s = self.g.fresh("s");
                format!("({{ {ac} {s} = {v}; ({rc}){{ .value = {{ {s}.ptr, {s}.len }}, .some = vt_utf8_valid({s}.ptr, {s}.len) }}; }})")
            }
            Builtin::Zeroed(t) => {
                let t = self.t(t);
                let ct = self.g.cty(t);
                format!("(({ct}){{0}})")
            }
            Builtin::Volatile => "0".into(),
            Builtin::VolatileLoad => {
                let p = self.expr(&args[0]);
                let ct = self.g.cty(ty);
                format!("(*(volatile {ct}*)({p}))")
            }
            Builtin::VolatileStore => {
                let p = self.expr(&args[0]);
                let vt = self.t(args[1].ty);
                let ct = self.g.cty(vt);
                let v = self.expr(&args[1]);
                format!("(void)(*(volatile {ct}*)({p}) = {v})")
            }
            Builtin::StrEq => {
                let l = self.borrowed(&args[0]);
                let r = self.borrowed(&args[1]);
                format!("vt_str_eq({l}, {r})")
            }
            Builtin::StrCompare => {
                let l = self.borrowed(&args[0]);
                let r = self.borrowed(&args[1]);
                format!("((int32_t)vt_str_cmp({l}, {r}))")
            }
        }
    }

    // ----- calls -------------------------------------------------------------

    fn call(&mut self, func: FuncId, gargs: &[GArg], args: &[Expr]) -> String {
        let def = self.g.p.funcs[func.0 as usize].clone();
        // Interface methods with impl generics are re-derived from the concrete receiver.
        let gargs: Vec<GArg> = if def.impl_of.is_some() && !args.is_empty() && def.receiver.is_some() {
            let rt = self.t(args[0].ty);
            let mut g = self.g.p.method_gargs(func, rt);
            let own = def.generics.len();
            let given: Vec<GArg> = gargs.iter().map(|a| self.garg(*a)).collect();
            if given.len() >= own {
                g.extend_from_slice(&given[given.len() - own..]);
            }
            g
        } else {
            gargs.iter().map(|a| self.garg(*a)).collect()
        };
        self.call_resolved(func, gargs, args)
    }

    fn call_resolved(&mut self, func: FuncId, gargs: Vec<GArg>, args: &[Expr]) -> String {
        let name = self.g.instance(func, gargs.clone());
        let def = self.g.p.funcs[func.0 as usize].clone();
        let sub = self.g.subst_for(func, &gargs);
        let has_recv = def.receiver.is_some() && args.len() == def.params.len() + 1;
        let mut out = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let (mode, pty) = if has_recv && i == 0 {
                let st = def.self_ty.map(|t| self.g.p.types.subst(t, &sub)).unwrap_or_else(|| self.t(a.ty));
                (def.receiver.unwrap(), st)
            } else {
                let pi = if has_recv { i - 1 } else { i };
                let prm = &def.params[pi];
                (prm.mode, self.g.p.types.subst(prm.ty, &sub))
            };
            let pass = if def.is_extern { Pass::Value } else { self.g.pass_of(mode, pty) };
            let s = match pass {
                Pass::Ptr => {
                    // Interface receivers on references (`ref[T]` values) are already pointers.
                    let at = self.t(a.ty);
                    if matches!(self.g.p.types.kind(at), TyKind::Ref(_)) { self.expr(a) } else { self.addr_of(a) }
                }
                Pass::Value => {
                    if mode == ParamMode::Own {
                        self.owned(a)
                    } else {
                        self.borrowed(a)
                    }
                }
            };
            out.push(s);
        }
        format!("{name}({})", out.join(", "))
    }

    fn spawn(&mut self, func: FuncId, gargs: &[GArg], args: &[Expr]) -> String {
        let gargs: Vec<GArg> = gargs.iter().map(|a| self.garg(*a)).collect();
        let key = (func, gargs.clone());
        let def = self.g.p.funcs[func.0 as usize].clone();
        let sub = self.g.subst_for(func, &gargs);
        let (thunk, args_ty) = match self.g.thunks.get(&key) {
            Some(t) => t.clone(),
            None => {
                let callee = self.g.instance(func, gargs.clone());
                let id = self.g.fresh("spawn");
                let args_ty = format!("vt_{id}_args");
                let thunk = format!("vt_{id}_thunk");
                let mut fields = Vec::new();
                let mut call_args = Vec::new();
                for (i, prm) in def.params.iter().enumerate() {
                    let t = self.g.p.types.subst(prm.ty, &sub);
                    let ct = self.g.cty(t);
                    if spawn_shares(self.g.p, prm.mode, t) {
                        // The task borrows the caller's value (see below).
                        fields.push(format!("{ct} *a{i};"));
                        call_args.push(format!("a->a{i}"));
                        continue;
                    }
                    fields.push(format!("{ct} a{i};"));
                    call_args.push(match self.g.pass_of(prm.mode, t) {
                        Pass::Ptr => format!("&a->a{i}"),
                        Pass::Value => format!("a->a{i}"),
                    });
                }
                let ret = self.g.ret_ctype(&def, &sub);
                if ret != "void" {
                    fields.push(format!("{ret} result;"));
                }
                if fields.is_empty() {
                    fields.push("uint8_t unused;".into());
                }
                let _ = writeln!(self.g.types_out, "typedef struct {args_ty} {{ {} }} {args_ty};", fields.join(" "));
                let call = format!("{callee}({})", call_args.join(", "));
                let body = if ret != "void" { format!("a->result = {call};") } else { format!("{call};") };
                let mut drops = String::new();
                for (i, prm) in def.params.iter().enumerate() {
                    let t = self.g.p.types.subst(prm.ty, &sub);
                    if prm.mode != ParamMode::Own && self.g.p.needs_drop(t) && !spawn_shares(self.g.p, prm.mode, t) {
                        let df = self.g.drop_fn(t);
                        let _ = write!(drops, " {df}(&a->a{i});");
                    }
                }
                let _ = writeln!(self.g.protos_out, "static void {thunk}(void *p);");
                let _ = writeln!(self.g.funcs_out, "static void {thunk}(void *p) {{ {args_ty} *a = ({args_ty}*)p; {body}{drops} }}\n");
                self.g.thunks.insert(key, (thunk.clone(), args_ty.clone()));
                (thunk, args_ty)
            }
        };
        let mut inits = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let prm_ty = self.g.p.types.subst(def.params[i].ty, &sub);
            if spawn_shares(self.g.p, def.params[i].mode, prm_ty) {
                // A borrowed value that owns resources is shared with the task
                // by address: copying it would free its resources twice. The
                // task handle is declared after the value, so it is joined
                // before the value is dropped. A fresh value gets a temporary
                // that lives until the end of the enclosing block.
                let v = if is_place(a) {
                    let p = self.lvalue(a);
                    format!("(&{p})")
                } else {
                    let ty = self.t(a.ty);
                    let v = self.expr(a);
                    let t = self.temp(ty);
                    self.push_exit_current(Exit::Drop { lv: t.clone(), ty, flag: None });
                    format!("({t} = {v}, &{t})")
                };
                inits.push(format!(".a{i} = {v}"));
                continue;
            }
            let v = self.owned(a);
            inits.push(format!(".a{i} = {v}"));
        }
        let ret = self.g.ret_ctype(&def, &sub);
        let result_off = if ret != "void" { format!("offsetof({args_ty}, result)") } else { "0".into() };
        let tn = self.g.fresh("sa");
        format!(
            "({{ {args_ty} {tn} = {{ {} }}; vt_task_spawn({thunk}, &{tn}, sizeof({args_ty}), {result_off}); }})",
            if inits.is_empty() { "0".to_string() } else { inits.join(", ") }
        )
    }

    // ----- match -----------------------------------------------------------------

    fn match_expr(&mut self, scrut: &Expr, arms: &[Arm], ty: TyId) -> String {
        let st = self.t(scrut.ty);
        let sc = self.g.cty(st);
        // A temporary that owns memory keeps a drop flag here, so that an arm
        // that moves its payload into a binding can cancel the drop.
        let mut temp_flag = None;
        let p = if !is_place(scrut) && self.g.p.needs_drop(st) && !matches!(scrut.kind, ExprKind::Move(_)) {
            let v = self.expr(scrut);
            let t = self.temp(st);
            let f = format!("{t}_f");
            self.decl(format!("bool {f} = 0;"));
            self.push_temp_exit(t.clone(), st, f.clone());
            temp_flag = Some(f.clone());
            format!("({t} = {v}, {f} = 1, &{t})")
        } else {
            self.addr_of(scrut)
        };
        let sp = self.g.fresh("ms");
        let end = self.label("match_end");
        let res = if ty == VOID || ty == NEVER { None } else { Some(self.temp(ty)) };
        let saved = std::mem::take(&mut self.out);
        let saved_indent = self.indent;
        self.indent = 0;
        self.line(&format!("{sc} *{sp} = {p};"));
        let path = format!("(*{sp})");
        for arm in arms {
            let tests: Vec<String> = arm.patterns.iter().map(|pt| self.pat_test(pt, &path, st)).collect();
            let test = if tests.len() == 1 { tests[0].clone() } else { format!("({})", tests.join(" || ")) };
            self.line(&format!("if ({test}) {{"));
            let mut owned_exits = Vec::new();
            if arm.patterns.len() == 1 {
                let mut binds = Vec::new();
                self.pat_binds(&arm.patterns[0], &path, st, &mut binds);
                for b in binds {
                    self.line(&format!("{b};"));
                }
                // Bindings that own the payload: the temporary no longer drops it.
                let mut bound = HashSet::new();
                pattern_locals(&arm.patterns[0], &mut bound);
                let mut bound: Vec<LocalId> = bound.into_iter().collect();
                bound.sort_by_key(|l| l.0);
                for l in bound {
                    let lt = self.t(self.def.locals[l.0 as usize].ty);
                    if matches!(self.g.p.types.kind(lt), TyKind::Ref(_)) || !self.g.p.needs_drop(lt) {
                        continue;
                    }
                    if let Some(f) = &temp_flag {
                        self.line(&format!("{f} = 0;"));
                    }
                    let flag = self.flags[l.0 as usize].clone();
                    if let Some(f) = &flag {
                        self.line(&format!("{f} = 1;"));
                    }
                    owned_exits.push(Exit::Drop { lv: self.local_name(l), ty: lt, flag });
                }
            }
            let guard = arm.guard.as_ref().map(|g| self.expr(g));
            if let Some(g) = &guard {
                self.line(&format!("if ({g}) {{"));
            }
            self.block_body_with(&arm.body, SKind::Value { res: res.clone(), end: end.clone() }, owned_exits);
            self.line(&format!("goto {end};"));
            if guard.is_some() {
                self.line("}");
            }
            self.line("}");
        }
        self.line("vt_panic_unreachable(__FILE__, __LINE__);");
        let code = format!("\n{}", std::mem::replace(&mut self.out, saved));
        self.indent = saved_indent;
        match res {
            Some(r) => format!("({{ {code} {end}: ; {r}; }})"),
            None => format!("({{ {code} {end}: ; }})"),
        }
    }

    fn pat_test(&mut self, p: &Pattern, path: &str, ty: TyId) -> String {
        let ty = self.g.p.strip_ref(ty);
        match p {
            Pattern::Wildcard | Pattern::Bind(_) => "1".into(),
            Pattern::Int(v) => match self.g.p.types.kind(ty).clone() {
                TyKind::Int(it) => format!("({path} == {})", int_literal(*v, it)),
                _ => format!("({path} == {v})"),
            },
            Pattern::Bool(b) => {
                if *b {
                    format!("({path})")
                } else {
                    format!("(!{path})")
                }
            }
            Pattern::Char(c) => format!("({path} == {c}u)"),
            Pattern::Str(s) => format!("vt_str_eq({path}, (vt_str){{ (const uint8_t*){}, {} }})", c_string(s), s.len()),
            Pattern::Float(f) => format!("({path} == {})", float_literal(*f)),
            Pattern::Range { lo, hi, inclusive } => {
                let (l, h) = match self.g.p.types.kind(ty).clone() {
                    TyKind::Int(it) => (int_literal(*lo, it), int_literal(*hi, it)),
                    _ => (format!("{lo}"), format!("{hi}")),
                };
                format!("({path} >= {l} && {path} {} {h})", if *inclusive { "<=" } else { "<" })
            }
            Pattern::None => format!("(!{path}.some)"),
            Pattern::Some(inner) => {
                let it = match self.g.p.types.kind(ty) {
                    TyKind::Optional(e) => *e,
                    _ => ERROR,
                };
                let t = self.pat_test(inner, &format!("{path}.value"), it);
                format!("({path}.some && {t})")
            }
            Pattern::Ok(inner) | Pattern::Err(inner) => {
                let (okt, errt) = match self.g.p.types.kind(ty) {
                    TyKind::Result(a, b) => (*a, *b),
                    _ => (ERROR, ERROR),
                };
                if matches!(p, Pattern::Ok(_)) {
                    let t = self.pat_test(inner, &format!("{path}.u.ok"), okt);
                    format!("(!{path}.is_err && {t})")
                } else {
                    let t = self.pat_test(inner, &format!("{path}.u.err"), errt);
                    format!("({path}.is_err && {t})")
                }
            }
            Pattern::Variant { variant, fields } => {
                let Some((a, subst)) = self.g.p.adt_subst(ty) else { return "0".into() };
                let def = self.g.p.adts[a.0 as usize].clone();
                match def.kind {
                    AdtKind::Enum { has_payload: false, .. } => format!("({path} == {})", def.variants[*variant as usize].value),
                    _ => {
                        let mut parts = vec![format!("{path}.tag == {variant}")];
                        for (i, fp) in fields.iter().enumerate() {
                            let ft = self.g.p.types.subst(def.variants[*variant as usize].fields[i].1, &subst);
                            let t = self.pat_test(fp, &format!("{path}.u.v{variant}.f{i}"), ft);
                            if t != "1" {
                                parts.push(t);
                            }
                        }
                        format!("({})", parts.join(" && "))
                    }
                }
            }
        }
    }

    fn pat_binds(&mut self, p: &Pattern, path: &str, ty: TyId, out: &mut Vec<String>) {
        // A `ref[T]` value (for example the payload of a `ref[T]?`) is a pointer in C.
        let tt = self.t(ty);
        let src_is_ref = matches!(self.g.p.types.kind(tt), TyKind::Ref(_));
        let ty = self.g.p.strip_ref(ty);
        match p {
            Pattern::Bind(l) => {
                let lt = self.t(self.def.locals[l.0 as usize].ty);
                let n = self.local_name(*l);
                let local_is_ref = matches!(self.g.p.types.kind(lt), TyKind::Ref(_));
                match (local_is_ref, src_is_ref) {
                    (true, false) => out.push(format!("{n} = &{path}")),
                    (false, true) => out.push(format!("{n} = *{path}")),
                    _ => out.push(format!("{n} = {path}")),
                }
            }
            Pattern::Some(inner) => {
                if let TyKind::Optional(e) = self.g.p.types.kind(ty).clone() {
                    self.pat_binds(inner, &format!("{path}.value"), e, out);
                }
            }
            Pattern::Ok(inner) => {
                if let TyKind::Result(a, _) = self.g.p.types.kind(ty).clone() {
                    self.pat_binds(inner, &format!("{path}.u.ok"), a, out);
                }
            }
            Pattern::Err(inner) => {
                if let TyKind::Result(_, b) = self.g.p.types.kind(ty).clone() {
                    self.pat_binds(inner, &format!("{path}.u.err"), b, out);
                }
            }
            Pattern::Variant { variant, fields } => {
                let Some((a, subst)) = self.g.p.adt_subst(ty) else { return };
                let def = self.g.p.adts[a.0 as usize].clone();
                for (i, fp) in fields.iter().enumerate() {
                    let ft = self.g.p.types.subst(def.variants[*variant as usize].fields[i].1, &subst);
                    self.pat_binds(fp, &format!("{path}.u.v{variant}.f{i}"), ft, out);
                }
            }
            _ => {}
        }
    }
}

/// A 64-bit integer literal (signed or unsigned) for a bound.
fn int_lit(v: i128) -> String {
    if v == i64::MIN as i128 {
        "(-9223372036854775807LL - 1)".into()
    } else if v > i64::MAX as i128 {
        format!("{v}ULL")
    } else {
        format!("{v}LL")
    }
}

/// Float bounds for float-to-int conversion: the value must lie strictly inside (min - 1, max + 1).
fn float_bound(v: i128, low: bool) -> String {
    let f = if low { v as f64 - 1.0 } else { v as f64 + 1.0 };
    float_literal(f)
}

fn reduce_identity(op: ReduceOp, kind: &TyKind) -> String {
    let is_float = matches!(kind, TyKind::Float(_));
    match op {
        ReduceOp::Add | ReduceOp::Or | ReduceOp::Xor => "0".into(),
        ReduceOp::Mul => "1".into(),
        ReduceOp::And => "~0".into(),
        ReduceOp::Min => {
            if is_float {
                "(1.0/0.0)".into()
            } else {
                "INT64_MAX".into()
            }
        }
        ReduceOp::Max => {
            if is_float {
                "(-1.0/0.0)".into()
            } else {
                "INT64_MIN".into()
            }
        }
    }
}

fn for_combine(fg: &mut FnGen, acc: &str, op: ReduceOp, _is_float: bool, ty: TyId, workers: &str) {
    let expr = |a: &str, b: &str| -> String {
        match op {
            ReduceOp::Add => format!("{a} + {b}"),
            ReduceOp::Mul => format!("{a} * {b}"),
            ReduceOp::And => format!("{a} & {b}"),
            ReduceOp::Or => format!("{a} | {b}"),
            ReduceOp::Xor => format!("{a} ^ {b}"),
            ReduceOp::Min => format!("({b} < {a} ? {b} : {a})"),
            ReduceOp::Max => format!("({b} > {a} ? {b} : {a})"),
        }
    };
    // Integer accumulation stays overflow-checked.
    let combined = match (fg.g.p.types.kind(ty).clone(), op) {
        (TyKind::Int(it), ReduceOp::Add) => format!("vt_add_{}({acc}, vt_parts[w], __FILE__, __LINE__)", int_suffix(it)),
        (TyKind::Int(it), ReduceOp::Mul) => format!("vt_mul_{}({acc}, vt_parts[w], __FILE__, __LINE__)", int_suffix(it)),
        _ => expr(acc, "vt_parts[w]"),
    };
    fg.line(&format!("for (size_t w = 0; w < {workers}; w++) {acc} = {combined};"));
}

fn collect_declared(b: &Block, out: &mut HashSet<LocalId>) {
    out.extend(b.locals.iter().copied());
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let(l, _) => {
                out.insert(*l);
            }
            StmtKind::When(_, t, e) => {
                collect_declared(t, out);
                if let Some(e) = e {
                    collect_declared(e, out);
                }
            }
            StmtKind::While(_, x, _) | StmtKind::Block(x) | StmtKind::Claim(x) | StmtKind::Unsafe(x) | StmtKind::Defer(x) => collect_declared(x, out),
            StmtKind::Each { index, value, body, .. } => {
                out.insert(*value);
                if let Some(i) = index {
                    out.insert(*i);
                }
                collect_declared(body, out);
            }
            StmtKind::Region { body, output, .. } => {
                collect_declared(body, out);
                if let Some(o) = output {
                    out.insert(*o);
                }
            }
            _ => {}
        }
        crate::sema::check::visit_stmt(s, &mut |e| collect_declared_expr(e, out));
    }
}

fn collect_declared_expr(e: &Expr, out: &mut HashSet<LocalId>) {
    match &e.kind {
        ExprKind::Match(_, arms) => {
            for a in arms {
                collect_declared(&a.body, out);
                for p in &a.patterns {
                    pattern_locals(p, out);
                }
            }
        }
        ExprKind::Is(_, p) => pattern_locals(p, out),
        ExprKind::Block(b) => collect_declared(b, out),
        _ => {}
    }
}

fn pattern_locals(p: &Pattern, out: &mut HashSet<LocalId>) {
    match p {
        Pattern::Bind(l) => {
            out.insert(*l);
        }
        Pattern::Some(i) | Pattern::Ok(i) | Pattern::Err(i) => pattern_locals(i, out),
        Pattern::Variant { fields, .. } => {
            for f in fields {
                pattern_locals(f, out);
            }
        }
        _ => {}
    }
}

fn collect_used_block(b: &Block, out: &mut Vec<LocalId>) {
    for s in &b.stmts {
        crate::sema::check::visit_stmt(s, &mut |e| {
            if let ExprKind::Local(l) | ExprKind::Move(l) = e.kind {
                if !out.contains(&l) {
                    out.push(l);
                }
            }
        });
        match &s.kind {
            StmtKind::Let(l, _) if !out.contains(l) => out.push(*l),
            _ => {}
        }
    }
}

/// Whether a spawned task receives this argument by address instead of by
/// copy: read-only borrows of values that own resources.
fn spawn_shares(p: &crate::sema::Program, mode: ParamMode, ty: TyId) -> bool {
    mode == ParamMode::Borrow && p.needs_drop(ty)
}
