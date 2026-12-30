//! Compile-time evaluation of constant expressions.
//!
//! Vanta 0.2 evaluates literals, constants, arithmetic, comparisons, casts,
//! `sizeof`/`alignof`, const generic parameters and aggregate literals, and
//! calls to ordinary functions: their bodies run in this evaluator, with
//! local variables, assignments, `when`, `while`, `each`, `match` and
//! recursion. Functions that do I/O, allocate, call C or use `unsafe` code
//! cannot run at compile time; the error says which construct stopped the
//! evaluation.

use std::collections::HashMap;
use std::rc::Rc;

use super::Program;
use super::layout::layout_of;
use super::tir::*;
use super::types::*;
use crate::syntax::ast::{BinOp, UnOp};

/// Upper bound on evaluation steps for one constant (loops and calls).
const MAX_STEPS: u32 = 5_000_000;
/// Upper bound on nested calls.
const MAX_DEPTH: usize = 200;

/// Why evaluation stopped early: an error, or control flow leaving a block.
enum Stop {
    Error(String),
    Return(Value),
    Yield(Value),
    Break,
    Continue,
}

impl From<String> for Stop {
    fn from(s: String) -> Self {
        Stop::Error(s)
    }
}

impl From<&str> for Stop {
    fn from(s: &str) -> Self {
        Stop::Error(s.to_string())
    }
}

type Res<T> = Result<T, Stop>;

/// The local variables of one function call.
struct Frame {
    func: Option<FuncId>,
    locals: Vec<Option<Value>>,
    subst: HashMap<ParamId, GArg>,
}

struct Eval<'a> {
    p: &'a mut Program,
    frames: Vec<Frame>,
    steps: u32,
    /// Function bodies, cloned once per evaluation.
    bodies: HashMap<FuncId, Rc<Block>>,
    /// The calls an error passed through, innermost first.
    trail: Vec<String>,
}

pub fn eval_const(p: &mut Program, e: &Expr) -> Result<Value, String> {
    eval_const_with(p, e, &HashMap::new())
}

pub fn eval_const_with(p: &mut Program, e: &Expr, subst: &HashMap<ParamId, GArg>) -> Result<Value, String> {
    let frame = Frame { func: None, locals: Vec::new(), subst: subst.clone() };
    let mut ev = Eval { p, frames: vec![frame], steps: 0, bodies: HashMap::new(), trail: Vec::new() };
    match ev.eval(e) {
        Ok(v) => Ok(v),
        Err(Stop::Error(msg)) if ev.trail.is_empty() => Err(msg),
        Err(Stop::Error(msg)) => {
            let path: Vec<String> = ev.trail.iter().rev().map(|n| format!("`{n}`")).collect();
            Err(format!("{msg} (reached through {})", path.join(" → ")))
        }
        Err(_) => Err("control flow leaves the constant expression".into()),
    }
}

/// For a failed `static assert a op b`, shows the values of both sides.
pub fn explain_failure(p: &mut Program, e: &Expr) -> Option<String> {
    let ExprKind::Binary(op, a, b) = &e.kind else { return None };
    if !op.is_comparison() {
        return None;
    }
    let l = eval_const(p, a).ok()?;
    let r = eval_const(p, b).ok()?;
    Some(format!("the left side is {} and the right side is {}", show(&l), show(&r)))
}

pub fn show(v: &Value) -> String {
    match v {
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format!("{f:?}"),
        Value::Bool(b) => b.to_string(),
        Value::Char(c) => char::from_u32(*c).map(|c| format!("{c:?}")).unwrap_or_else(|| format!("{c:#x}")),
        Value::Str(s) => format!("{:?}", String::from_utf8_lossy(s)),
        Value::Array(a) => format!("[{}]", a.iter().map(show).collect::<Vec<_>>().join(", ")),
        Value::Struct(a) => format!("({})", a.iter().map(show).collect::<Vec<_>>().join(", ")),
        Value::Void => "void".into(),
    }
}

/// One step from a local variable to the place an assignment writes.
enum PathStep {
    Field(usize),
    Index(usize),
}

impl Eval<'_> {
    fn int_range(&self, ty: TyId, v: i128) -> Res<Value> {
        if let Some(it) = self.p.types.as_int(ty) {
            if v < it.min() || v > it.max() {
                return Err(format!("the result {v} does not fit in `{}`", it.name()).into());
            }
        }
        Ok(Value::Int(v))
    }

    fn step(&mut self) -> Res<()> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err("evaluation is too long (more than 5 million steps)".into());
        }
        Ok(())
    }

    fn frame(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("a frame")
    }

    fn local(&mut self, l: LocalId) -> Res<Value> {
        let in_function = self.frames.last().is_some_and(|f| f.func.is_some());
        match self.frame().locals.get(l.0 as usize) {
            Some(Some(v)) => Ok(v.clone()),
            Some(None) => Err("reads a variable before it has a value".into()),
            None if in_function => Err("reads a variable that is not known here".into()),
            None => Err("uses a variable, which only has a value at run time".into()),
        }
    }

    fn set_local(&mut self, l: LocalId, v: Value) {
        let locals = &mut self.frame().locals;
        let i = l.0 as usize;
        if locals.len() <= i {
            locals.resize(i + 1, None);
        }
        locals[i] = Some(v);
    }

    /// The value of a variable declared without one: zero for numbers and arrays of numbers.
    fn zero_value(&self, ty: TyId) -> Option<Value> {
        match self.p.types.kind(ty) {
            TyKind::Int(_) => Some(Value::Int(0)),
            TyKind::Float(_) => Some(Value::Float(0.0)),
            TyKind::Bool => Some(Value::Bool(false)),
            TyKind::Char => Some(Value::Char(0)),
            TyKind::Array(elem, Len::Known(n)) if *n <= 1 << 20 => {
                let z = self.zero_value(*elem)?;
                Some(Value::Array(vec![z; *n as usize]))
            }
            _ => None,
        }
    }

    fn components_of(&mut self, ty: TyId) -> usize {
        match self.p.adt_subst(ty) {
            Some((a, _)) => self.p.adts[a.0 as usize].components.len(),
            None => 0,
        }
    }

    // ----- expressions -------------------------------------------------------

    fn eval(&mut self, e: &Expr) -> Res<Value> {
        self.step()?;
        match &e.kind {
            ExprKind::Int(v) => Ok(Value::Int(*v)),
            ExprKind::Float(v) => Ok(Value::Float(*v)),
            ExprKind::Bool(v) => Ok(Value::Bool(*v)),
            ExprKind::Char(v) => Ok(Value::Char(*v)),
            ExprKind::Str(v) => Ok(Value::Str(v.clone())),
            ExprKind::Void => Ok(Value::Void),
            ExprKind::Local(l) | ExprKind::Move(l) => self.local(*l),
            ExprKind::Global(g) => {
                let def = &self.p.globals[g.0 as usize];
                if def.mutable {
                    return Err(format!("`{}` is a mutable variable", def.name).into());
                }
                if let Some(v) = &def.value {
                    return Ok(v.clone());
                }
                match def.init.clone() {
                    Some(init) => self.eval(&init),
                    None => Err(format!("the value of `{}` is not known yet", def.name).into()),
                }
            }
            ExprKind::ConstParam(p) => match self.frames.last().and_then(|f| f.subst.get(p)) {
                Some(GArg::Const(v)) => Ok(Value::Int(*v)),
                _ => Err("depends on a generic parameter".into()),
            },
            ExprKind::Builtin(Builtin::SizeOf(t) | Builtin::AlignOf(t), _) => {
                let size = matches!(e.kind, ExprKind::Builtin(Builtin::SizeOf(_), _));
                let subst = &self.frames.last().expect("a frame").subst;
                let t = self.p.types.subst(*t, subst);
                if self.p.types.has_params(t) {
                    return Err("the size depends on a generic parameter".into());
                }
                match layout_of(self.p, t) {
                    Some(l) => Ok(Value::Int(if size { l.size } else { l.align } as i128)),
                    None => Err("the type has no known size".into()),
                }
            }
            ExprKind::Builtin(Builtin::Len, args) => match self.eval(&args[0])? {
                Value::Str(s) => Ok(Value::Int(s.len() as i128)),
                Value::Array(a) => Ok(Value::Int(a.len() as i128)),
                _ => Err("`len` of a non-constant value".into()),
            },
            ExprKind::Builtin(Builtin::StrEq, args) => {
                let a = self.eval(&args[0])?;
                let b = self.eval(&args[1])?;
                match (a, b) {
                    (Value::Str(a), Value::Str(b)) => Ok(Value::Bool(a == b)),
                    _ => Err("compares values that are not constant strings".into()),
                }
            }
            ExprKind::StrIndex(base, index) => {
                let b = self.eval(base)?;
                let i = self.eval(index)?;
                match (b, i) {
                    (Value::Str(s), Value::Int(i)) => match usize::try_from(i).ok().and_then(|i| s.get(i)) {
                        Some(byte) => Ok(Value::Int(*byte as i128)),
                        None => Err(format!("index {i} is out of bounds").into()),
                    },
                    _ => Err("cannot index this value at compile time".into()),
                }
            }
            ExprKind::ArrayToSpan(x) => self.eval(x),
            ExprKind::Widen(x) => {
                let v = self.eval(x)?;
                Ok(match (v, self.p.types.kind(e.ty)) {
                    (Value::Int(i), TyKind::Float(_)) => Value::Float(i as f64),
                    (v, _) => v,
                })
            }
            ExprKind::Unary(op, x) => {
                let v = self.eval(x)?;
                match (op, v) {
                    (UnOp::Neg, Value::Int(i)) => self.int_range(e.ty, -i),
                    (UnOp::Neg, Value::Float(f)) => Ok(Value::Float(-f)),
                    (UnOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
                    (UnOp::BitNot, Value::Int(i)) => {
                        let it = self.p.types.as_int(e.ty).unwrap_or(IntTy::I64);
                        Ok(Value::Int(wrap(!i, it)))
                    }
                    _ => Err("unsupported operand".into()),
                }
            }
            ExprKind::Binary(op, a, b) => {
                if matches!(op, BinOp::And | BinOp::Or) {
                    let Value::Bool(l) = self.eval(a)? else { return Err("expected bool".into()) };
                    if (*op == BinOp::And && !l) || (*op == BinOp::Or && l) {
                        return Ok(Value::Bool(l));
                    }
                    return self.eval(b);
                }
                let l = self.eval(a)?;
                let r = self.eval(b)?;
                self.binary(*op, l, r, a.ty, e.ty)
            }
            ExprKind::Cast(x, kind) => {
                let v = self.eval(x)?;
                let to = self.p.types.as_int(e.ty);
                match (kind, v) {
                    (CastKind::Int | CastKind::CharToInt | CastKind::EnumToInt, Value::Int(i)) => self.int_range(e.ty, i),
                    (CastKind::CharToInt, Value::Char(c)) => self.int_range(e.ty, c as i128),
                    (CastKind::IntWrap, Value::Int(i)) => Ok(Value::Int(wrap(i, to.unwrap_or(IntTy::I64)))),
                    (CastKind::BoolToInt, Value::Bool(b)) => Ok(Value::Int(b as i128)),
                    (CastKind::IntToFloat, Value::Int(i)) => Ok(Value::Float(i as f64)),
                    (CastKind::Float, Value::Float(f)) => Ok(Value::Float(if e.ty == F32 { f as f32 as f64 } else { f })),
                    (CastKind::FloatToInt, Value::Float(f)) => {
                        if f.is_nan() {
                            return Err("NaN cannot be converted to an integer".into());
                        }
                        self.int_range(e.ty, f.trunc() as i128)
                    }
                    (CastKind::IntToChar, Value::Int(i)) => match u32::try_from(i).ok().and_then(char::from_u32) {
                        Some(c) => Ok(Value::Char(c as u32)),
                        None => Err(format!("{i} is not a valid character").into()),
                    },
                    (CastKind::Distinct, v) => Ok(v),
                    _ => Err("this conversion is not evaluated at compile time".into()),
                }
            }
            ExprKind::Array(xs) => {
                let mut out = Vec::with_capacity(xs.len());
                for x in xs {
                    out.push(self.eval(x)?);
                }
                Ok(Value::Array(out))
            }
            ExprKind::ArrayRepeat(x, n) => {
                if *n > 1 << 20 {
                    return Err("array is too large to build at compile time".into());
                }
                let v = self.eval(x)?;
                Ok(Value::Array(vec![v; *n as usize]))
            }
            ExprKind::Struct { fields, components, .. } => {
                let mut out = Vec::new();
                for c in components {
                    out.push(self.eval(c)?);
                }
                for f in fields {
                    out.push(self.eval(f)?);
                }
                Ok(Value::Struct(out))
            }
            ExprKind::Variant { adt, variant, fields, .. } if fields.is_empty() => {
                let v = &self.p.adts[adt.0 as usize].variants[*variant as usize];
                Ok(Value::Int(v.value))
            }
            ExprKind::Index(base, index) => {
                let b = self.eval(base)?;
                let i = self.eval(index)?;
                match (b, i) {
                    (Value::Array(a), Value::Int(i)) => match usize::try_from(i).ok().and_then(|i| a.get(i)) {
                        Some(v) => Ok(v.clone()),
                        None => Err(format!("index {i} is out of bounds").into()),
                    },
                    _ => Err("cannot index this value at compile time".into()),
                }
            }
            ExprKind::Field(base, idx) => {
                let b = self.eval(base)?;
                let comps = self.components_of(base.ty);
                match b {
                    Value::Struct(f) => f.get(comps + *idx as usize).cloned().ok_or_else(|| "bad field".into()),
                    _ => Err("cannot read this field at compile time".into()),
                }
            }
            ExprKind::Component(base, idx) => match self.eval(base)? {
                Value::Struct(f) => f.get(*idx as usize).cloned().ok_or_else(|| "bad component".into()),
                _ => Err("cannot read this component at compile time".into()),
            },
            ExprKind::Call { func, gargs, args } => self.call(*func, gargs, args),
            ExprKind::Block(b) => match self.exec_block(b) {
                Ok(()) => Ok(Value::Void),
                Err(Stop::Yield(v)) => Ok(v),
                Err(other) => Err(other),
            },
            ExprKind::Match(scrutinee, arms) => {
                let v = self.eval(scrutinee)?;
                for arm in arms {
                    let mut matched = false;
                    for pat in &arm.patterns {
                        if self.matches(&v, pat, scrutinee.ty)? {
                            matched = true;
                            break;
                        }
                    }
                    if !matched {
                        continue;
                    }
                    if let Some(g) = &arm.guard {
                        match self.eval(g)? {
                            Value::Bool(true) => {}
                            Value::Bool(false) => continue,
                            _ => return Err("a guard is not a bool".into()),
                        }
                    }
                    return match self.exec_block(&arm.body) {
                        Ok(()) => Ok(Value::Void),
                        Err(Stop::Yield(v)) => Ok(v),
                        Err(other) => Err(other),
                    };
                }
                Err("no `match` arm matches the value".into())
            }
            ExprKind::Is(x, pat) => {
                let v = self.eval(x)?;
                Ok(Value::Bool(self.matches(&v, pat, x.ty)?))
            }
            ExprKind::WrapOk(_) | ExprKind::WrapErr(_) | ExprKind::Try(_) => {
                Err("results (`T ! E`) are not evaluated at compile time; return the value directly".into())
            }
            ExprKind::WrapSome(_) | ExprKind::None | ExprKind::Coalesce(..) => Err("optional values are not evaluated at compile time".into()),
            ExprKind::RefOf(_) | ExprKind::Deref(_) => Err("references and `mut` parameters are not evaluated at compile time".into()),
            ExprKind::CallIface { .. } | ExprKind::CallDyn { .. } | ExprKind::CallPtr(..) => {
                Err("interface calls and function pointers are not evaluated at compile time".into())
            }
            ExprKind::StrConcat(..) => Err("building strings allocates memory, which cannot happen at compile time".into()),
            ExprKind::Spawn { .. } | ExprKind::Await(_) => Err("tasks cannot run at compile time".into()),
            _ => Err("this expression is not evaluated at compile time".into()),
        }
    }

    fn call(&mut self, func: FuncId, gargs: &[GArg], args: &[Expr]) -> Res<Value> {
        let (name, is_extern, has_body, kind, generics, nlocals, receiver) = {
            let def = &self.p.funcs[func.0 as usize];
            (def.path.clone(), def.is_extern, def.body.is_some(), def.kind, def.generics.clone(), def.locals.len(), def.receiver.is_some())
        };
        if is_extern {
            return Err(format!("calls the C function `{name}`, which cannot run at compile time").into());
        }
        if !has_body {
            return Err(format!("calls `{name}`, whose body cannot be evaluated here (a function cannot use itself in its own constants)").into());
        }
        if kind == FuncKind::Init {
            return Err(format!("calls the initializer `{name}`, which cannot run at compile time").into());
        }
        let nparams = self.p.funcs[func.0 as usize].params.len() + usize::from(receiver);
        if args.len() != nparams {
            return Err(format!("cannot evaluate the call of `{name}` at compile time").into());
        }
        if self.frames.len() > MAX_DEPTH {
            return Err(format!("calls are nested more than {MAX_DEPTH} deep (in `{name}`)").into());
        }
        let mut values = Vec::with_capacity(args.len());
        for a in args {
            values.push(self.eval(a)?);
        }
        let mut subst = HashMap::new();
        for (param, garg) in generics.iter().zip(gargs) {
            let garg = match garg {
                GArg::ConstParam(p) => self.frames.last().and_then(|f| f.subst.get(p)).copied().unwrap_or(*garg),
                other => *other,
            };
            subst.insert(*param, garg);
        }
        let mut locals = vec![None; nlocals];
        for (i, v) in values.into_iter().enumerate() {
            if i < locals.len() {
                locals[i] = Some(v);
            }
        }
        let body = match self.bodies.get(&func) {
            Some(b) => b.clone(),
            None => {
                let b = Rc::new(self.p.funcs[func.0 as usize].body.clone().expect("checked above"));
                self.bodies.insert(func, b.clone());
                b
            }
        };
        self.frames.push(Frame { func: Some(func), locals, subst });
        let result = self.exec_block(&body);
        self.frames.pop();
        match result {
            Ok(()) => Ok(Value::Void),
            Err(Stop::Return(v)) => Ok(v),
            Err(Stop::Error(msg)) => {
                self.trail.push(name);
                Err(Stop::Error(msg))
            }
            Err(_) => Err(format!("control flow leaves `{name}` unexpectedly").into()),
        }
    }

    /// Does `v` match `pat`? Binds pattern variables in the current frame.
    fn matches(&mut self, v: &Value, pat: &Pattern, ty: TyId) -> Res<bool> {
        Ok(match (pat, v) {
            (Pattern::Wildcard, _) => true,
            (Pattern::Bind(l), _) => {
                self.set_local(*l, v.clone());
                true
            }
            (Pattern::Int(p), Value::Int(x)) => p == x,
            (Pattern::Bool(p), Value::Bool(x)) => p == x,
            (Pattern::Char(p), Value::Char(x)) => p == x,
            (Pattern::Str(p), Value::Str(x)) => p == x,
            (Pattern::Float(p), Value::Float(x)) => p == x,
            (Pattern::Range { lo, hi, inclusive }, Value::Int(x)) => x >= lo && if *inclusive { x <= hi } else { x < hi },
            (Pattern::Range { lo, hi, inclusive }, Value::Char(x)) => {
                let x = *x as i128;
                x >= *lo && if *inclusive { x <= *hi } else { x < *hi }
            }
            (Pattern::Variant { variant, fields }, Value::Int(x)) if fields.is_empty() => match self.p.adt_subst(ty) {
                Some((a, _)) => self.p.adts[a.0 as usize].variants.get(*variant as usize).is_some_and(|d| d.value == *x),
                None => return Err("cannot match this value at compile time".into()),
            },
            _ => return Err("this pattern is not evaluated at compile time".into()),
        })
    }

    // ----- statements --------------------------------------------------------

    fn exec_block(&mut self, b: &Block) -> Res<()> {
        let mut defers: Vec<&Block> = Vec::new();
        let mut result = Ok(());
        for s in &b.stmts {
            if let StmtKind::Defer(d) = &s.kind {
                defers.push(d);
                continue;
            }
            result = self.exec(s);
            if result.is_err() {
                break;
            }
        }
        for d in defers.into_iter().rev() {
            match self.exec_block(d) {
                Ok(()) => {}
                Err(Stop::Error(msg)) => return Err(Stop::Error(msg)),
                Err(_) => {}
            }
        }
        result
    }

    fn exec(&mut self, s: &Stmt) -> Res<()> {
        self.step()?;
        match &s.kind {
            StmtKind::Let(l, Some(e)) => {
                let v = self.eval(e)?;
                self.set_local(*l, v);
            }
            StmtKind::Let(l, None) => {
                let ty = match self.frames.last().and_then(|f| f.func) {
                    Some(f) => self.p.funcs[f.0 as usize].locals.get(l.0 as usize).map(|x| x.ty),
                    None => None,
                };
                let zero = ty.and_then(|t| self.zero_value(t));
                let locals = &mut self.frame().locals;
                let i = l.0 as usize;
                if locals.len() <= i {
                    locals.resize(i + 1, None);
                }
                locals[i] = zero;
            }
            StmtKind::Assign(place, value) => {
                let v = self.eval(value)?;
                self.assign(place, v)?;
            }
            StmtKind::OpAssign(op, place, value) => {
                let old = self.eval(place)?;
                let r = self.eval(value)?;
                let v = self.binary(*op, old, r, place.ty, place.ty)?;
                self.assign(place, v)?;
            }
            StmtKind::Expr(e) => {
                self.eval(e)?;
            }
            StmtKind::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e)?,
                    None => Value::Void,
                };
                return Err(Stop::Return(v));
            }
            StmtKind::Yield(e) => {
                let v = self.eval(e)?;
                return Err(Stop::Yield(v));
            }
            StmtKind::Fail(_) => return Err("the function fails (`fail`) at compile time".into()),
            StmtKind::Break => return Err(Stop::Break),
            StmtKind::Continue => return Err(Stop::Continue),
            StmtKind::Defer(_) => {}
            StmtKind::When(c, then, otherwise) => match self.eval(c)? {
                Value::Bool(true) => self.exec_block(then)?,
                Value::Bool(false) => {
                    if let Some(o) = otherwise {
                        self.exec_block(o)?;
                    }
                }
                _ => return Err("a condition is not a bool".into()),
            },
            StmtKind::While(c, body, _) => loop {
                match self.eval(c)? {
                    Value::Bool(true) => {}
                    Value::Bool(false) => break,
                    _ => return Err("a condition is not a bool".into()),
                }
                match self.exec_block(body) {
                    Ok(()) | Err(Stop::Continue) => {}
                    Err(Stop::Break) => break,
                    Err(other) => return Err(other),
                }
            },
            StmtKind::Each { index, value, by_ref, iter, body, .. } => {
                if *by_ref {
                    return Err("`each ref` is not evaluated at compile time".into());
                }
                let items: Vec<Value> = match iter {
                    IterKind::Range { lo, hi, inclusive } => {
                        let (Value::Int(lo), Value::Int(hi)) = (self.eval(lo)?, self.eval(hi)?) else {
                            return Err("a range bound is not an integer".into());
                        };
                        let hi = if *inclusive { hi } else { hi - 1 };
                        if hi - lo > 10_000_000 {
                            return Err("the range is too long to run at compile time".into());
                        }
                        (lo..=hi).map(Value::Int).collect()
                    }
                    IterKind::Span(e) => match self.eval(e)? {
                        Value::Array(a) => a,
                        _ => return Err("iterates over a value that is not a constant array".into()),
                    },
                    IterKind::Chars(e) => match self.eval(e)? {
                        Value::Str(s) => String::from_utf8_lossy(&s).chars().map(|c| Value::Char(c as u32)).collect(),
                        _ => return Err("iterates over a value that is not a constant string".into()),
                    },
                    IterKind::Iterator { .. } => return Err("iterators are not evaluated at compile time".into()),
                };
                for (i, item) in items.into_iter().enumerate() {
                    if let Some(ix) = index {
                        self.set_local(*ix, Value::Int(i as i128));
                    }
                    self.set_local(*value, item);
                    match self.exec_block(body) {
                        Ok(()) | Err(Stop::Continue) => {}
                        Err(Stop::Break) => break,
                        Err(other) => return Err(other),
                    }
                }
            }
            StmtKind::Block(b) | StmtKind::Claim(b) => self.exec_block(b)?,
            StmtKind::Assert(c, _, text) => match self.eval(c)? {
                Value::Bool(true) => {}
                _ => return Err(format!("the assertion `{text}` fails").into()),
            },
            StmtKind::Contract(c, text) => match self.eval(c)? {
                Value::Bool(true) => {}
                _ => return Err(format!("the contract `{text}` is violated").into()),
            },
            StmtKind::Unsafe(_) => return Err("`unsafe` code cannot run at compile time".into()),
            StmtKind::Region { .. } => return Err("regions are not evaluated at compile time".into()),
        }
        Ok(())
    }

    /// Writes `v` to a place: a local, or a field or element inside one.
    fn assign(&mut self, place: &Expr, v: Value) -> Res<()> {
        let mut path = Vec::new();
        let mut cur = place;
        let root = loop {
            match &cur.kind {
                ExprKind::Local(l) => break *l,
                ExprKind::Field(base, idx) => {
                    let comps = self.components_of(base.ty);
                    path.push(PathStep::Field(comps + *idx as usize));
                    cur = base;
                }
                ExprKind::Component(base, idx) => {
                    path.push(PathStep::Field(*idx as usize));
                    cur = base;
                }
                ExprKind::Index(base, index) => {
                    let Value::Int(i) = self.eval(index)? else { return Err("an index is not an integer".into()) };
                    let i = usize::try_from(i).map_err(|_| Stop::Error(format!("index {i} is out of bounds")))?;
                    path.push(PathStep::Index(i));
                    cur = base;
                }
                _ => return Err("assigns to a place that is not evaluated at compile time".into()),
            }
        };
        if path.is_empty() {
            self.set_local(root, v);
            return Ok(());
        }
        let Some(Some(slot)) = self.frame().locals.get_mut(root.0 as usize) else {
            return Err("assigns into a variable before it has a value".into());
        };
        let mut target = slot;
        for step in path.iter().rev() {
            target = match (step, target) {
                (PathStep::Field(i), Value::Struct(f)) => f.get_mut(*i).ok_or(Stop::Error("bad field".into()))?,
                (PathStep::Index(i), Value::Array(a)) => {
                    let len = a.len();
                    a.get_mut(*i).ok_or_else(|| Stop::Error(format!("index {i} is out of bounds for length {len}")))?
                }
                _ => return Err("assigns into a value that is not evaluated at compile time".into()),
            };
        }
        *target = v;
        Ok(())
    }

    fn binary(&mut self, op: BinOp, l: Value, r: Value, operand_ty: TyId, ty: TyId) -> Res<Value> {
        let operand_int = self.p.types.as_int(operand_ty).unwrap_or(IntTy::I64);
        match (l, r) {
            (Value::Int(x), Value::Int(y)) => {
                let v = match op {
                    BinOp::Add => x.checked_add(y),
                    BinOp::Sub => x.checked_sub(y),
                    BinOp::Mul => x.checked_mul(y),
                    BinOp::Div | BinOp::Rem => {
                        if y == 0 {
                            return Err("division by zero".into());
                        }
                        if op == BinOp::Div { x.checked_div(y) } else { x.checked_rem(y) }
                    }
                    BinOp::AddWrap => return Ok(Value::Int(wrap(x.wrapping_add(y), operand_int))),
                    BinOp::SubWrap => return Ok(Value::Int(wrap(x.wrapping_sub(y), operand_int))),
                    BinOp::MulWrap => return Ok(Value::Int(wrap(x.wrapping_mul(y), operand_int))),
                    BinOp::BitAnd => Some(x & y),
                    BinOp::BitOr => Some(x | y),
                    BinOp::BitXor => Some(x ^ y),
                    BinOp::Shl | BinOp::Shr => {
                        if y < 0 || y >= operand_int.bits() as i128 {
                            return Err(format!("shift amount {y} is out of range").into());
                        }
                        if op == BinOp::Shl { Some(wrap(x << y, operand_int)) } else { Some(x >> y) }
                    }
                    BinOp::Eq => return Ok(Value::Bool(x == y)),
                    BinOp::Ne => return Ok(Value::Bool(x != y)),
                    BinOp::Lt => return Ok(Value::Bool(x < y)),
                    BinOp::Le => return Ok(Value::Bool(x <= y)),
                    BinOp::Gt => return Ok(Value::Bool(x > y)),
                    BinOp::Ge => return Ok(Value::Bool(x >= y)),
                    _ => None,
                };
                match v {
                    Some(v) => self.int_range(ty, v),
                    None => Err("arithmetic overflow".into()),
                }
            }
            (Value::Float(x), Value::Float(y)) => Ok(match op {
                BinOp::Add => Value::Float(x + y),
                BinOp::Sub => Value::Float(x - y),
                BinOp::Mul => Value::Float(x * y),
                BinOp::Div => Value::Float(x / y),
                BinOp::Rem => Value::Float(x % y),
                BinOp::Eq => Value::Bool(x == y),
                BinOp::Ne => Value::Bool(x != y),
                BinOp::Lt => Value::Bool(x < y),
                BinOp::Le => Value::Bool(x <= y),
                BinOp::Gt => Value::Bool(x > y),
                BinOp::Ge => Value::Bool(x >= y),
                _ => return Err("unsupported float operator".into()),
            }),
            (Value::Bool(x), Value::Bool(y)) => Ok(Value::Bool(match op {
                BinOp::Eq => x == y,
                BinOp::Ne => x != y,
                BinOp::BitAnd => x & y,
                BinOp::BitOr => x | y,
                BinOp::BitXor => x ^ y,
                _ => return Err("unsupported bool operator".into()),
            })),
            (Value::Char(x), Value::Char(y)) => Ok(Value::Bool(match op {
                BinOp::Eq => x == y,
                BinOp::Ne => x != y,
                BinOp::Lt => x < y,
                BinOp::Le => x <= y,
                BinOp::Gt => x > y,
                BinOp::Ge => x >= y,
                _ => return Err("unsupported char operator".into()),
            })),
            (Value::Str(x), Value::Str(y)) => Ok(Value::Bool(match op {
                BinOp::Eq => x == y,
                BinOp::Ne => x != y,
                _ => return Err("unsupported string operator".into()),
            })),
            _ => Err("operands are not constants of the same kind".into()),
        }
    }
}

fn wrap(v: i128, it: IntTy) -> i128 {
    let bits = it.bits();
    let mask: u128 = if bits >= 128 { u128::MAX } else { (1u128 << bits) - 1 };
    let u = (v as u128) & mask;
    if it.signed() && bits < 128 && (u >> (bits - 1)) & 1 == 1 { (u | !mask) as i128 } else { u as i128 }
}
