//! Compile-time evaluation of constant expressions.
//!
//! Vanta 0.1 evaluates literals, constants, arithmetic, comparisons, casts,
//! `sizeof`/`alignof`, const generic parameters and aggregate literals. Calls
//! to ordinary functions are not evaluated at compile time yet; that is
//! documented as planned work.

use std::collections::HashMap;

use super::Program;
use super::layout::layout_of;
use super::tir::*;
use super::types::*;
use crate::syntax::ast::{BinOp, UnOp};

const MAX_STEPS: u32 = 100_000;

struct Eval<'a> {
    p: &'a mut Program,
    subst: &'a HashMap<ParamId, GArg>,
    steps: u32,
}

pub fn eval_const(p: &mut Program, e: &Expr) -> Result<Value, String> {
    let empty = HashMap::new();
    Eval { p, subst: &empty, steps: 0 }.eval(e)
}

pub fn eval_const_with(p: &mut Program, e: &Expr, subst: &HashMap<ParamId, GArg>) -> Result<Value, String> {
    Eval { p, subst, steps: 0 }.eval(e)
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

impl Eval<'_> {
    fn int_range(&self, ty: TyId, v: i128) -> Result<Value, String> {
        if let Some(it) = self.p.types.as_int(ty) {
            if v < it.min() || v > it.max() {
                return Err(format!("the result {v} does not fit in `{}`", it.name()));
            }
        }
        Ok(Value::Int(v))
    }

    fn eval(&mut self, e: &Expr) -> Result<Value, String> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Err("evaluation is too long".into());
        }
        match &e.kind {
            ExprKind::Int(v) => Ok(Value::Int(*v)),
            ExprKind::Float(v) => Ok(Value::Float(*v)),
            ExprKind::Bool(v) => Ok(Value::Bool(*v)),
            ExprKind::Char(v) => Ok(Value::Char(*v)),
            ExprKind::Str(v) => Ok(Value::Str(v.clone())),
            ExprKind::Void => Ok(Value::Void),
            ExprKind::Global(g) => {
                let def = &self.p.globals[g.0 as usize];
                if def.mutable {
                    return Err(format!("`{}` is a mutable variable", def.name));
                }
                if let Some(v) = &def.value {
                    return Ok(v.clone());
                }
                match def.init.clone() {
                    Some(init) => self.eval(&init),
                    None => Err(format!("the value of `{}` is not known yet", def.name)),
                }
            }
            ExprKind::ConstParam(p) => match self.subst.get(p) {
                Some(GArg::Const(v)) => Ok(Value::Int(*v)),
                _ => Err("depends on a generic parameter".into()),
            },
            ExprKind::Builtin(Builtin::SizeOf(t) | Builtin::AlignOf(t), _) => {
                let size = matches!(e.kind, ExprKind::Builtin(Builtin::SizeOf(_), _));
                let t = self.p.types.subst(*t, self.subst);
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
            ExprKind::Binary(op, a, b) => self.binary(*op, a, b, e.ty),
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
                        None => Err(format!("{i} is not a valid character")),
                    },
                    (CastKind::Distinct, v) => Ok(v),
                    _ => Err("this conversion is not evaluated at compile time".into()),
                }
            }
            ExprKind::Array(xs) => Ok(Value::Array(xs.iter().map(|x| self.eval(x)).collect::<Result<_, _>>()?)),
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
                    (Value::Array(a), Value::Int(i)) => {
                        a.get(usize::try_from(i).map_err(|_| "negative index")?).cloned().ok_or_else(|| format!("index {i} is out of bounds"))
                    }
                    _ => Err("cannot index this value at compile time".into()),
                }
            }
            ExprKind::Field(base, idx) => {
                let b = self.eval(base)?;
                let comps = match self.p.adt_subst(base.ty) {
                    Some((a, _)) => self.p.adts[a.0 as usize].components.len(),
                    None => 0,
                };
                match b {
                    Value::Struct(f) => f.get(comps + *idx as usize).cloned().ok_or_else(|| "bad field".into()),
                    _ => Err("cannot read this field at compile time".into()),
                }
            }
            ExprKind::Local(_) | ExprKind::Move(_) => Err("uses a variable, which only has a value at run time".into()),
            ExprKind::Call { func, .. } => {
                let name = self.p.funcs[func.0 as usize].name.clone();
                Err(format!("calls `{name}`; function calls are not evaluated at compile time in Vanta 0.1"))
            }
            _ => Err("this expression is not evaluated at compile time".into()),
        }
    }

    fn binary(&mut self, op: BinOp, a: &Expr, b: &Expr, ty: TyId) -> Result<Value, String> {
        if matches!(op, BinOp::And | BinOp::Or) {
            let Value::Bool(l) = self.eval(a)? else { return Err("expected bool".into()) };
            if (op == BinOp::And && !l) || (op == BinOp::Or && l) {
                return Ok(Value::Bool(l));
            }
            return self.eval(b);
        }
        let l = self.eval(a)?;
        let r = self.eval(b)?;
        let operand_int = self.p.types.as_int(a.ty).unwrap_or(IntTy::I64);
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
                            return Err(format!("shift amount {y} is out of range"));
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
