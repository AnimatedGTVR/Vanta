//! Memory layout: size and alignment of every concrete type, computed with the
//! same rules the C backend uses to emit structures. The two must agree;
//! `extern type` structures follow C's declared-order layout.
//!
//! Default structures keep components first, then order fields by decreasing
//! alignment to avoid padding. `extern type` keeps declared order (C layout).

use super::Program;
use super::tir::AdtKind;
use super::types::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
}

fn align_up(v: u64, a: u64) -> u64 {
    if a <= 1 { v } else { v.div_ceil(a) * a }
}

/// Field emission order for a structure: indices into `fields`.
pub fn field_order(p: &Program, adt: AdtId, field_tys: &[TyId]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..field_tys.len()).collect();
    if !p.adts[adt.0 as usize].is_extern {
        let aligns: Vec<u64> = field_tys.iter().map(|t| layout_of(p, *t).map_or(8, |l| l.align)).collect();
        order.sort_by(|a, b| aligns[*b].cmp(&aligns[*a]).then(a.cmp(b)));
    }
    order
}

/// The tag type width for a tagged union with `n` variants.
pub fn tag_bytes(n: usize) -> u64 {
    if n <= 256 {
        1
    } else if n <= 65536 {
        2
    } else {
        4
    }
}

pub fn layout_of(p: &Program, ty: TyId) -> Option<Layout> {
    layout_in(p, ty, &HashMap::new(), 0)
}

fn layout_in(p: &Program, ty: TyId, subst: &HashMap<ParamId, GArg>, depth: u32) -> Option<Layout> {
    if depth > 64 {
        return None;
    }
    let l = |size, align| Some(Layout { size, align });
    match p.types.kind(ty) {
        TyKind::Void | TyKind::Never => l(0, 1),
        TyKind::Bool => l(1, 1),
        TyKind::Char => l(4, 4),
        TyKind::Int(i) => {
            let b = (i.bits() / 8) as u64;
            l(b, b)
        }
        TyKind::Float(FloatTy::F32) => l(4, 4),
        TyKind::Float(FloatTy::F64) => l(8, 8),
        TyKind::Str | TyKind::Span(_) | TyKind::Dyn(_) => l(16, 8),
        TyKind::Ptr(_) | TyKind::Ref(_) | TyKind::Func(..) | TyKind::Task(_) => l(8, 8),
        TyKind::Array(e, Len::Known(n)) => {
            let el = layout_in(p, *e, subst, depth + 1)?;
            l(el.size.checked_mul(*n)?, el.align)
        }
        TyKind::Optional(e) => {
            let el = layout_in(p, *e, subst, depth + 1)?;
            if el.size == 0 {
                return l(1, 1);
            }
            l(align_up(el.size + 1, el.align), el.align)
        }
        TyKind::Result(t, e) => {
            let a = layout_in(p, *t, subst, depth + 1)?;
            let b = layout_in(p, *e, subst, depth + 1)?;
            let align = a.align.max(b.align).max(1);
            let payload = a.size.max(b.size);
            l(align_up(payload + 1, align), align)
        }
        TyKind::Param(param) => match subst.get(param) {
            Some(GArg::Ty(t)) => layout_in(p, *t, &HashMap::new(), depth + 1),
            _ => None,
        },
        TyKind::Adt(a, args) => {
            let def = &p.adts[a.0 as usize];
            let inner: HashMap<ParamId, GArg> = def
                .generics
                .iter()
                .copied()
                .zip(args.iter().map(|arg| match arg {
                    GArg::ConstParam(q) => subst.get(q).copied().unwrap_or(*arg),
                    GArg::Ty(t) => match p.types.kind(*t) {
                        TyKind::Param(q) => subst.get(q).copied().unwrap_or(*arg),
                        _ => *arg,
                    },
                    other => *other,
                }))
                .collect();
            let resolve = |t: TyId| -> Option<Layout> {
                match p.types.kind(t) {
                    TyKind::Array(e, Len::Param(q)) => match inner.get(q) {
                        Some(GArg::Const(n)) => {
                            let el = layout_in(p, *e, &inner, depth + 1)?;
                            Some(Layout { size: el.size * *n as u64, align: el.align })
                        }
                        _ => None,
                    },
                    _ => layout_in(p, t, &inner, depth + 1),
                }
            };
            match &def.kind {
                AdtKind::Distinct(t) => resolve(*t),
                AdtKind::Enum { repr, has_payload: false } => layout_in(p, *repr, subst, depth + 1),
                AdtKind::Enum { has_payload: true, .. } => {
                    let tag = tag_bytes(def.variants.len());
                    let mut usize_ = 0;
                    let mut ualign = 1;
                    for v in &def.variants {
                        let mut off = 0;
                        let mut al = 1;
                        for (_, t) in &v.fields {
                            let fl = resolve(*t)?;
                            off = align_up(off, fl.align) + fl.size;
                            al = al.max(fl.align);
                        }
                        let vs = align_up(off, al);
                        usize_ = usize_.max(vs);
                        ualign = ualign.max(al);
                    }
                    let align = ualign.max(tag);
                    l(align_up(align_up(tag, ualign) + usize_, align), align)
                }
                AdtKind::Struct => {
                    let mut items: Vec<Layout> = Vec::new();
                    for c in &def.components {
                        items.push(resolve(*c)?);
                    }
                    let fl: Vec<Layout> = def.fields.iter().map(|f| resolve(f.ty)).collect::<Option<_>>()?;
                    let mut order: Vec<usize> = (0..fl.len()).collect();
                    if !def.is_extern {
                        order.sort_by(|x, y| fl[*y].align.cmp(&fl[*x].align).then(x.cmp(y)));
                    }
                    for i in order {
                        items.push(fl[i]);
                    }
                    if items.iter().all(|i| i.size == 0) {
                        return l(1, 1);
                    }
                    let mut off = 0;
                    let mut align = 1;
                    for it in items {
                        if it.size == 0 {
                            continue;
                        }
                        off = align_up(off, it.align) + it.size;
                        align = align.max(it.align);
                    }
                    l(align_up(off, align), align)
                }
            }
        }
        _ => None,
    }
}

/// A structure that contains itself by value (directly or through arrays,
/// optionals, components or variants) would have infinite size.
pub fn has_infinite_size(p: &Program, adt: AdtId) -> bool {
    let mut stack = vec![adt];
    contains_adt(p, adt, adt, &mut stack)
}

fn contains_adt(p: &Program, current: AdtId, target: AdtId, stack: &mut Vec<AdtId>) -> bool {
    let def = &p.adts[current.0 as usize];
    let tys: Vec<TyId> = def
        .fields
        .iter()
        .map(|f| f.ty)
        .chain(def.components.iter().copied())
        .chain(def.variants.iter().flat_map(|v| v.fields.iter().map(|(_, t)| *t)))
        .collect();
    tys.into_iter().any(|t| ty_contains(p, t, target, stack))
}

fn ty_contains(p: &Program, ty: TyId, target: AdtId, stack: &mut Vec<AdtId>) -> bool {
    match p.types.kind(ty) {
        TyKind::Array(e, _) | TyKind::Optional(e) => ty_contains(p, *e, target, stack),
        TyKind::Result(a, b) => ty_contains(p, *a, target, stack) || ty_contains(p, *b, target, stack),
        TyKind::Adt(a, _) => {
            if *a == target {
                return true;
            }
            if stack.contains(a) {
                return false;
            }
            stack.push(*a);
            let r = contains_adt(p, *a, target, stack);
            stack.pop();
            r
        }
        _ => false,
    }
}
