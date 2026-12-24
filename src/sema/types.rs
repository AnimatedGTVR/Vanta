//! Interned types. Every distinct type is stored once and named by a `TyId`,
//! so comparisons are integer comparisons and substitution is memoized.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TyId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AdtId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IfaceId(pub u32);

/// A generic parameter, unique across the whole program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParamId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IntTy {
    I8,
    I16,
    I32,
    I64,
    Isize,
    U8,
    U16,
    U32,
    U64,
    Usize,
}

impl IntTy {
    pub fn signed(self) -> bool {
        matches!(self, IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::I64 | IntTy::Isize)
    }

    /// Width in bits (pointer-sized types are 64-bit on all supported targets).
    pub fn bits(self) -> u32 {
        match self {
            IntTy::I8 | IntTy::U8 => 8,
            IntTy::I16 | IntTy::U16 => 16,
            IntTy::I32 | IntTy::U32 => 32,
            IntTy::I64 | IntTy::U64 | IntTy::Isize | IntTy::Usize => 64,
        }
    }

    pub fn min(self) -> i128 {
        if self.signed() {
            -(1i128 << (self.bits() - 1))
        } else {
            0
        }
    }

    pub fn max(self) -> i128 {
        if self.signed() {
            (1i128 << (self.bits() - 1)) - 1
        } else {
            (1i128 << self.bits()) - 1
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            IntTy::I8 => "i8",
            IntTy::I16 => "i16",
            IntTy::I32 => "i32",
            IntTy::I64 => "i64",
            IntTy::Isize => "isize",
            IntTy::U8 => "u8",
            IntTy::U16 => "u16",
            IntTy::U32 => "u32",
            IntTy::U64 => "u64",
            IntTy::Usize => "usize",
        }
    }

    pub fn from_name(name: &str) -> Option<IntTy> {
        Some(match name {
            "i8" => IntTy::I8,
            "i16" => IntTy::I16,
            "i32" => IntTy::I32,
            "i64" => IntTy::I64,
            "isize" => IntTy::Isize,
            "u8" => IntTy::U8,
            "u16" => IntTy::U16,
            "u32" => IntTy::U32,
            "u64" => IntTy::U64,
            "usize" => IntTy::Usize,
            _ => return None,
        })
    }

    /// `self` converts to `to` without loss for every value on every supported
    /// target. Pointer-sized types count as 64 bits when converting from them and
    /// as 32 bits when converting to them.
    pub fn widens_to(self, to: IntTy) -> bool {
        if self == to {
            return true;
        }
        let from_bits = self.bits();
        let to_bits = match to {
            IntTy::Isize | IntTy::Usize => 32,
            other => other.bits(),
        };
        match (self.signed(), to.signed()) {
            (true, true) | (false, false) => from_bits <= to_bits,
            (false, true) => from_bits < to_bits,
            (true, false) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloatTy {
    F32,
    F64,
}

/// A generic argument: a type or a constant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GArg {
    Ty(TyId),
    Const(i128),
    /// An unresolved const generic parameter (inside generic code).
    ConstParam(ParamId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Len {
    Known(u64),
    Param(ParamId),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TyKind {
    Error,
    Void,
    Never,
    Bool,
    Char,
    Int(IntTy),
    Float(FloatTy),
    /// The type of an integer literal before context picks a concrete type.
    IntLit,
    FloatLit,
    /// The type of `none` before context picks an optional type.
    NoneLit,
    /// The type of `null` before context picks a pointer type.
    NullLit,
    Str,
    Array(TyId, Len),
    Span(TyId),
    Ptr(TyId),
    Ref(TyId),
    Optional(TyId),
    Result(TyId, TyId),
    Adt(AdtId, Vec<GArg>),
    Param(ParamId),
    Func(Vec<TyId>, TyId),
    Dyn(IfaceId),
    Task(TyId),
}

pub struct Types {
    kinds: Vec<TyKind>,
    map: HashMap<TyKind, TyId>,
}

pub const ERROR: TyId = TyId(0);
pub const VOID: TyId = TyId(1);
pub const NEVER: TyId = TyId(2);
pub const BOOL: TyId = TyId(3);
pub const CHAR: TyId = TyId(4);
pub const INT_LIT: TyId = TyId(5);
pub const FLOAT_LIT: TyId = TyId(6);
pub const NONE_LIT: TyId = TyId(7);
pub const NULL_LIT: TyId = TyId(8);
pub const STR: TyId = TyId(9);
pub const F32: TyId = TyId(10);
pub const F64: TyId = TyId(11);
pub const I8: TyId = TyId(12);
pub const I16: TyId = TyId(13);
pub const I32: TyId = TyId(14);
pub const I64: TyId = TyId(15);
pub const ISIZE: TyId = TyId(16);
pub const U8: TyId = TyId(17);
pub const U16: TyId = TyId(18);
pub const U32: TyId = TyId(19);
pub const U64: TyId = TyId(20);
pub const USIZE: TyId = TyId(21);

impl Default for Types {
    fn default() -> Self {
        Self::new()
    }
}

impl Types {
    pub fn new() -> Types {
        let mut t = Types {
            kinds: Vec::new(),
            map: HashMap::new(),
        };
        for kind in [
            TyKind::Error,
            TyKind::Void,
            TyKind::Never,
            TyKind::Bool,
            TyKind::Char,
            TyKind::IntLit,
            TyKind::FloatLit,
            TyKind::NoneLit,
            TyKind::NullLit,
            TyKind::Str,
            TyKind::Float(FloatTy::F32),
            TyKind::Float(FloatTy::F64),
            TyKind::Int(IntTy::I8),
            TyKind::Int(IntTy::I16),
            TyKind::Int(IntTy::I32),
            TyKind::Int(IntTy::I64),
            TyKind::Int(IntTy::Isize),
            TyKind::Int(IntTy::U8),
            TyKind::Int(IntTy::U16),
            TyKind::Int(IntTy::U32),
            TyKind::Int(IntTy::U64),
            TyKind::Int(IntTy::Usize),
        ] {
            t.intern(kind);
        }
        t
    }

    pub fn intern(&mut self, kind: TyKind) -> TyId {
        if let Some(id) = self.map.get(&kind) {
            return *id;
        }
        let id = TyId(self.kinds.len() as u32);
        self.kinds.push(kind.clone());
        self.map.insert(kind, id);
        id
    }

    pub fn kind(&self, id: TyId) -> &TyKind {
        &self.kinds[id.0 as usize]
    }

    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    pub fn int(&self, ty: IntTy) -> TyId {
        match ty {
            IntTy::I8 => I8,
            IntTy::I16 => I16,
            IntTy::I32 => I32,
            IntTy::I64 => I64,
            IntTy::Isize => ISIZE,
            IntTy::U8 => U8,
            IntTy::U16 => U16,
            IntTy::U32 => U32,
            IntTy::U64 => U64,
            IntTy::Usize => USIZE,
        }
    }

    pub fn span(&mut self, elem: TyId) -> TyId {
        self.intern(TyKind::Span(elem))
    }

    pub fn ptr(&mut self, elem: TyId) -> TyId {
        self.intern(TyKind::Ptr(elem))
    }

    pub fn reference(&mut self, elem: TyId) -> TyId {
        self.intern(TyKind::Ref(elem))
    }

    pub fn optional(&mut self, elem: TyId) -> TyId {
        self.intern(TyKind::Optional(elem))
    }

    pub fn array(&mut self, elem: TyId, len: u64) -> TyId {
        self.intern(TyKind::Array(elem, Len::Known(len)))
    }

    pub fn as_int(&self, id: TyId) -> Option<IntTy> {
        match self.kind(id) {
            TyKind::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn is_int(&self, id: TyId) -> bool {
        matches!(self.kind(id), TyKind::Int(_) | TyKind::IntLit)
    }

    pub fn is_float(&self, id: TyId) -> bool {
        matches!(self.kind(id), TyKind::Float(_) | TyKind::FloatLit)
    }

    pub fn is_numeric(&self, id: TyId) -> bool {
        self.is_int(id) || self.is_float(id)
    }

    pub fn is_literal(&self, id: TyId) -> bool {
        matches!(self.kind(id), TyKind::IntLit | TyKind::FloatLit | TyKind::NoneLit | TyKind::NullLit)
    }

    pub fn is_error(&self, id: TyId) -> bool {
        id == ERROR
    }

    /// The type contains a generic parameter.
    pub fn has_params(&self, id: TyId) -> bool {
        match self.kind(id) {
            TyKind::Param(_) => true,
            TyKind::Array(e, len) => matches!(len, Len::Param(_)) || self.has_params(*e),
            TyKind::Span(e) | TyKind::Ptr(e) | TyKind::Ref(e) | TyKind::Optional(e) | TyKind::Task(e) => self.has_params(*e),
            TyKind::Result(a, b) => self.has_params(*a) || self.has_params(*b),
            TyKind::Adt(_, args) => args.iter().any(|a| match a {
                GArg::Ty(t) => self.has_params(*t),
                GArg::ConstParam(_) => true,
                GArg::Const(_) => false,
            }),
            TyKind::Func(ps, r) => ps.iter().any(|p| self.has_params(*p)) || self.has_params(*r),
            _ => false,
        }
    }

    /// Whether the type mentions generic parameter `g`.
    pub fn mentions_param(&self, id: TyId, g: ParamId) -> bool {
        match self.kind(id) {
            TyKind::Param(p) => *p == g,
            TyKind::Array(e, _) | TyKind::Span(e) | TyKind::Ptr(e) | TyKind::Ref(e) | TyKind::Optional(e) | TyKind::Task(e) => self.mentions_param(*e, g),
            TyKind::Result(a, b) => self.mentions_param(*a, g) || self.mentions_param(*b, g),
            TyKind::Adt(_, args) => args.iter().any(|a| matches!(a, GArg::Ty(t) if self.mentions_param(*t, g))),
            TyKind::Func(ps, r) => ps.iter().any(|p| self.mentions_param(*p, g)) || self.mentions_param(*r, g),
            _ => false,
        }
    }

    /// Replaces generic parameters according to `subst`.
    pub fn subst(&mut self, id: TyId, subst: &HashMap<ParamId, GArg>) -> TyId {
        if subst.is_empty() || !self.has_params(id) {
            return id;
        }
        let kind = self.kind(id).clone();
        let new = match kind {
            TyKind::Param(p) => match subst.get(&p) {
                Some(GArg::Ty(t)) => return *t,
                _ => return id,
            },
            TyKind::Array(e, len) => {
                let e = self.subst(e, subst);
                let len = match len {
                    Len::Param(p) => match subst.get(&p) {
                        Some(GArg::Const(c)) => Len::Known(*c as u64),
                        Some(GArg::ConstParam(q)) => Len::Param(*q),
                        _ => len,
                    },
                    other => other,
                };
                TyKind::Array(e, len)
            }
            TyKind::Span(e) => TyKind::Span(self.subst(e, subst)),
            TyKind::Ptr(e) => TyKind::Ptr(self.subst(e, subst)),
            TyKind::Ref(e) => TyKind::Ref(self.subst(e, subst)),
            TyKind::Optional(e) => TyKind::Optional(self.subst(e, subst)),
            TyKind::Task(e) => TyKind::Task(self.subst(e, subst)),
            TyKind::Result(a, b) => {
                let a = self.subst(a, subst);
                let b = self.subst(b, subst);
                TyKind::Result(a, b)
            }
            TyKind::Adt(adt, args) => {
                let args = args.iter().map(|a| self.subst_arg(*a, subst)).collect();
                TyKind::Adt(adt, args)
            }
            TyKind::Func(ps, r) => {
                let ps = ps.iter().map(|p| self.subst(*p, subst)).collect();
                let r = self.subst(r, subst);
                TyKind::Func(ps, r)
            }
            other => other,
        };
        self.intern(new)
    }

    pub fn subst_arg(&mut self, arg: GArg, subst: &HashMap<ParamId, GArg>) -> GArg {
        match arg {
            GArg::Ty(t) => GArg::Ty(self.subst(t, subst)),
            GArg::ConstParam(p) => subst.get(&p).copied().unwrap_or(arg),
            other => other,
        }
    }
}
