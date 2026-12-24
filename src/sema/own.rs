//! Move checking: a forward dataflow pass over each function body that rejects
//! any use of a value after it may have been moved, including moves in earlier
//! loop iterations. Values that own resources are dropped exactly once; code
//! generation uses drop flags for locals that are moved on only some paths.

use std::collections::{HashMap, HashSet};

use super::Program;
use super::tir::*;
use crate::diag::{Diagnostic, Diagnostics, FileId};
use crate::syntax::token::Span;

/// `None` means the point is unreachable.
type State = Option<HashMap<LocalId, Span>>;

struct Flow<'a> {
    locals: &'a [Local],
    file: FileId,
    diags: Vec<Diagnostic>,
    reported: HashSet<LocalId>,
    /// Loop entry states for break/continue.
    loop_breaks: Vec<State>,
    /// States at `continue`, which flow into the next iteration.
    loop_continues: Vec<State>,
    in_defer: usize,
    defer_outer: Vec<HashSet<LocalId>>,
    declared: Vec<HashSet<LocalId>>,
    /// Locals moved on at least one path (need drop flags).
    pub moved_any: HashSet<LocalId>,
    /// Locals declared without a value: the state maps them to their
    /// declaration until every path assigns them.
    uninit_decl: HashMap<LocalId, Span>,
    /// Fixed-size arrays declared without a value are zero-filled buffers.
    zero_filled: HashSet<LocalId>,
}

pub fn check_program(p: &mut Program, diags: &mut Diagnostics) {
    for fi in 0..p.funcs.len() {
        let Some(body) = p.funcs[fi].body.take() else { continue };
        let (out, moved) = {
            let f = &p.funcs[fi];
            let zero_filled: HashSet<LocalId> = f
                .locals
                .iter()
                .enumerate()
                .filter(|(_, l)| matches!(p.types.kind(l.ty), super::types::TyKind::Array(..)))
                .map(|(i, _)| LocalId(i as u32))
                .collect();
            let mut flow = Flow {
                locals: &f.locals,
                file: f.file,
                diags: Vec::new(),
                reported: HashSet::new(),
                loop_breaks: Vec::new(),
                loop_continues: Vec::new(),
                in_defer: 0,
                defer_outer: Vec::new(),
                declared: vec![HashSet::new()],
                moved_any: HashSet::new(),
                uninit_decl: HashMap::new(),
                zero_filled,
            };
            let mut st: State = Some(HashMap::new());
            flow.block(&body, &mut st);
            (flow.diags, flow.moved_any)
        };
        for d in out {
            diags.push(d);
        }
        p.funcs[fi].body = Some(body);
        p.funcs[fi].moved_locals = moved.into_iter().collect();
        p.funcs[fi].moved_locals.sort_by_key(|l| l.0);
    }
}

fn join(a: &State, b: &State) -> State {
    match (a, b) {
        (None, x) | (x, None) => x.clone(),
        (Some(x), Some(y)) => {
            let mut out = x.clone();
            for (k, v) in y {
                out.entry(*k).or_insert(*v);
            }
            Some(out)
        }
    }
}

impl Flow<'_> {
    fn use_local(&mut self, l: LocalId, span: Span, st: &State) {
        let Some(s) = st else { return };
        if let Some(moved_at) = s.get(&l) {
            if self.uninit_decl.get(&l) == Some(moved_at) {
                if self.reported.insert(l) {
                    let name = &self.locals[l.0 as usize].name;
                    self.diags.push(
                        Diagnostic::error("V0317", format!("`{name}` is used before it is assigned a value"))
                            .at(self.file, span, "used here")
                            .also(self.file, *moved_at, "declared here without a value")
                            .help(format!("give `{name}` an initial value, or assign it on every path before this use")),
                    );
                }
                return;
            }
            if self.reported.insert(l) {
                let name = &self.locals[l.0 as usize].name;
                let again = *moved_at == span;
                let msg = if again { format!("`{name}` is moved in an earlier iteration of the loop") } else { format!("use of moved value `{name}`") };
                let mut d = Diagnostic::error("V0315", msg).at(self.file, span, "used after move");
                if !again {
                    d = d.also(self.file, *moved_at, "value moved here");
                }
                d = d.help(format!("assign a new value to `{name}` before using it again, or pass it without moving if the callee only reads it"));
                self.diags.push(d);
            }
        }
    }

    fn move_local(&mut self, l: LocalId, span: Span, st: &mut State) {
        self.use_local(l, span, st);
        if self.in_defer > 0 && self.defer_outer.last().is_some_and(|o| o.contains(&l)) {
            let name = &self.locals[l.0 as usize].name;
            self.diags.push(
                Diagnostic::error("V0316", format!("`defer` cannot move `{name}`, which is declared outside it"))
                    .at(self.file, span, "moved inside defer")
                    .help("deferred code runs when the block ends; it may only borrow outer values"),
            );
        }
        self.moved_any.insert(l);
        if let Some(s) = st {
            s.insert(l, span);
        }
    }

    fn reinit(&mut self, l: LocalId, st: &mut State) {
        if let Some(s) = st {
            s.remove(&l);
        }
    }

    fn block(&mut self, b: &Block, st: &mut State) {
        for s in &b.stmts {
            self.stmt(s, st);
        }
        // Locals leaving scope are no longer tracked.
        if let Some(s) = st {
            for l in &b.locals {
                s.remove(l);
            }
        }
    }

    fn stmt(&mut self, s: &Stmt, st: &mut State) {
        match &s.kind {
            StmtKind::Let(l, init) => {
                if let Some(e) = init {
                    self.expr(e, st);
                }
                if let Some(d) = self.declared.last_mut() {
                    d.insert(*l);
                }
                self.reinit(*l, st);
                if init.is_none() && !self.zero_filled.contains(l) {
                    self.uninit_decl.insert(*l, s.span);
                    if let Some(m) = st {
                        m.insert(*l, s.span);
                    }
                }
            }
            StmtKind::Assign(place, value) => {
                self.expr(value, st);
                match &place.kind {
                    ExprKind::Local(l) => self.reinit(*l, st),
                    _ => self.place(place, st),
                }
            }
            StmtKind::OpAssign(_, place, value) => {
                self.expr(value, st);
                self.place(place, st);
            }
            StmtKind::Expr(e) | StmtKind::Contract(e, _) => self.expr(e, st),
            StmtKind::Assert(c, m, _) => {
                self.expr(c, st);
                if let Some(m) = m {
                    self.expr(m, st);
                }
            }
            StmtKind::Return(v) => {
                if let Some(v) = v {
                    self.expr(v, st);
                }
                *st = None;
            }
            StmtKind::Fail(v) => {
                self.expr(v, st);
                *st = None;
            }
            StmtKind::Yield(v) => {
                self.expr(v, st);
                // A yield ends the value block; following code is unreachable.
            }
            StmtKind::Break => {
                if let Some(top) = self.loop_breaks.last_mut() {
                    *top = join(top, st);
                }
                *st = None;
            }
            StmtKind::Continue => {
                if let Some(top) = self.loop_continues.last_mut() {
                    *top = join(top, st);
                }
                *st = None;
            }
            StmtKind::Defer(b) => {
                let outer: HashSet<LocalId> = self.declared.iter().flatten().copied().collect();
                self.defer_outer.push(outer);
                self.in_defer += 1;
                // Deferred code runs at scope exit; check it against the current state.
                let mut tmp = st.clone();
                self.block(b, &mut tmp);
                self.in_defer -= 1;
                self.defer_outer.pop();
            }
            StmtKind::When(c, t, e) => {
                self.expr(c, st);
                let mut a = st.clone();
                self.scoped(t, &mut a);
                let mut b = st.clone();
                if let Some(e) = e {
                    self.scoped(e, &mut b);
                }
                *st = join(&a, &b);
            }
            StmtKind::While(c, body, _) => {
                self.loop_flow(Some(c), None, body, st);
            }
            StmtKind::Each { iter, body, .. } => {
                match iter {
                    IterKind::Range { lo, hi, .. } => {
                        self.expr(lo, st);
                        self.expr(hi, st);
                    }
                    IterKind::Span(e) | IterKind::Chars(e) | IterKind::Iterator { value: e, .. } => self.place(e, st),
                }
                self.loop_flow(None, None, body, st);
            }
            StmtKind::Claim(b) | StmtKind::Unsafe(b) | StmtKind::Block(b) => self.scoped(b, st),
            StmtKind::Region { body, .. } => {
                self.scoped(body, st);
                if st.is_none() {
                    *st = Some(HashMap::new());
                }
            }
        }
    }

    fn scoped(&mut self, b: &Block, st: &mut State) {
        self.declared.push(HashSet::new());
        self.block(b, st);
        self.declared.pop();
    }

    /// Runs the loop body until the moved set stops growing, so that moves in
    /// one iteration are seen by uses in the next.
    fn loop_flow(&mut self, cond: Option<&Expr>, _step: Option<&Expr>, body: &Block, st: &mut State) {
        let mut entry = st.clone();
        // The moved set only grows, so this reaches a fixed point; the bound
        // is a safeguard.
        for _ in 0..16 {
            let mut s = entry.clone();
            if let Some(c) = cond {
                self.expr(c, &mut s);
            }
            self.loop_breaks.push(None);
            self.loop_continues.push(None);
            self.scoped(body, &mut s);
            let breaks = self.loop_breaks.pop().unwrap();
            let continues = self.loop_continues.pop().unwrap();
            let s = join(&s, &continues);
            let next = join(&entry, &s);
            let exit = join(&join(&entry, &s), &breaks);
            if next == entry {
                *st = exit;
                return;
            }
            // Mark moves carried into the next iteration with their original span
            // so the diagnostic can say "earlier iteration".
            entry = next;
            *st = exit;
        }
    }

    /// A place being read or borrowed (not moved).
    fn place(&mut self, e: &Expr, st: &mut State) {
        self.expr(e, st);
    }

    fn expr(&mut self, e: &Expr, st: &mut State) {
        match &e.kind {
            ExprKind::Local(l) => self.use_local(*l, e.span, st),
            ExprKind::Move(l) => self.move_local(*l, e.span, st),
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
            | ExprKind::Await(b)
            | ExprKind::ToDyn(b, _, _) => self.expr(b, st),
            ExprKind::Index(a, b) | ExprKind::PtrIndex(a, b) | ExprKind::StrIndex(a, b) | ExprKind::StrConcat(a, b) => {
                self.expr(a, st);
                self.expr(b, st);
            }
            ExprKind::Binary(op, a, b) => {
                self.expr(a, st);
                if matches!(op, crate::syntax::ast::BinOp::And | crate::syntax::ast::BinOp::Or) {
                    let mut s2 = st.clone();
                    self.expr(b, &mut s2);
                    *st = join(st, &s2);
                } else {
                    self.expr(b, st);
                }
            }
            ExprKind::Coalesce(a, b) => {
                self.expr(a, st);
                let mut s2 = st.clone();
                self.expr(b, &mut s2);
                *st = join(st, &s2);
            }
            ExprKind::Slice { base, lo, hi, .. } => {
                self.expr(base, st);
                if let Some(x) = lo {
                    self.expr(x, st);
                }
                if let Some(x) = hi {
                    self.expr(x, st);
                }
            }
            ExprKind::Call { args, .. }
            | ExprKind::CallIface { args, .. }
            | ExprKind::CallDyn { args, .. }
            | ExprKind::Builtin(_, args)
            | ExprKind::Array(args)
            | ExprKind::Variant { fields: args, .. }
            | ExprKind::Spawn { args, .. } => {
                for a in args {
                    self.expr(a, st);
                }
            }
            ExprKind::CallPtr(f, args) => {
                self.expr(f, st);
                for a in args {
                    self.expr(a, st);
                }
            }
            ExprKind::Struct { fields, components, .. } => {
                for a in components.iter().chain(fields) {
                    self.expr(a, st);
                }
            }
            ExprKind::ArrayRepeat(x, _) | ExprKind::Try(x) => self.expr(x, st),
            ExprKind::Is(x, _) => self.expr(x, st),
            ExprKind::Match(s, arms) => {
                self.expr(s, st);
                let mut out: State = None;
                for arm in arms {
                    let mut a = st.clone();
                    if let Some(g) = &arm.guard {
                        self.expr(g, &mut a);
                    }
                    self.scoped(&arm.body, &mut a);
                    // A yielding arm ends in a reachable state for the match result.
                    out = join(&out, &a);
                }
                *st = if arms.is_empty() { st.clone() } else { out };
            }
            ExprKind::Block(b) => self.scoped(b, st),
            _ => {}
        }
    }
}

/// Collects locals that a block moves (used by code generation for drop flags).
pub fn moved_locals(f: &FuncDef) -> &[LocalId] {
    &f.moved_locals
}
