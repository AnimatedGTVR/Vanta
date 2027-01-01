//! Recursive-descent parser with Pratt expression parsing.
//!
//! Grammar rules that keep Vanta predictable:
//! - A statement ends at a line break, `;` or `]`. An expression continues onto
//!   the next line only inside `( )` or an array literal, after a binary
//!   operator, or when the next line starts with `.`.
//! - `[` joined to the previous token (`xs[0]`, `span[u8]`, `max[i32]`) is a
//!   suffix: indexing, generic arguments or an array type. `[` after
//!   whitespace starts a block or an array literal.
//! - Conditions of `when` and `while` are parenthesized.

use super::ast::*;
use super::lexer::{Lexed, unescape};
use super::token::{Span, Tk, Token};
use crate::diag::{Diagnostic, FileId};

const MAX_DEPTH: u32 = 200;

pub fn parse(source: &str, lexed: &Lexed, file: FileId) -> (File, Vec<Diagnostic>) {
    let mut parser = Parser { src: source, tokens: &lexed.tokens, pos: 0, file, errors: Vec::new(), nl_stack: vec![false], depth: 0 };
    let file = parser.file();
    (file, parser.errors)
}

type PResult<T> = Result<T, Diagnostic>;

struct Parser<'a> {
    src: &'a str,
    tokens: &'a [Token],
    pos: usize,
    file: FileId,
    errors: Vec<Diagnostic>,
    /// Top: whether line breaks are insignificant (inside parentheses or literals).
    nl_stack: Vec<bool>,
    depth: u32,
}

const PRIMITIVE_CONST_TYPES: &[&str] = &["int", "i8", "i16", "i32", "i64", "isize", "u8", "u16", "u32", "u64", "usize", "bool", "char"];

impl<'a> Parser<'a> {
    // ----- token helpers -------------------------------------------------

    fn tok(&self) -> Token {
        self.tokens[self.pos]
    }

    fn peek(&self) -> Tk {
        self.tokens[self.pos].kind
    }

    fn peek_at(&self, n: usize) -> Tk {
        self.tokens.get(self.pos + n).map_or(Tk::Eof, |t| t.kind)
    }

    fn tok_at(&self, n: usize) -> Token {
        self.tokens[(self.pos + n).min(self.tokens.len() - 1)]
    }

    fn text(&self, t: Token) -> &'a str {
        &self.src[t.span.start as usize..t.span.end as usize]
    }

    fn bump(&mut self) -> Token {
        let t = self.tokens[self.pos];
        if t.kind != Tk::Eof {
            self.pos += 1;
        }
        t
    }

    fn at(&self, kind: Tk) -> bool {
        self.peek() == kind
    }

    fn eat(&mut self, kind: Tk) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn prev_span(&self) -> Span {
        if self.pos == 0 { Span::default() } else { self.tokens[self.pos - 1].span }
    }

    fn err_here(&self, message: impl Into<String>, label: impl Into<String>) -> Diagnostic {
        let t = self.tok();
        let span = if t.kind == Tk::Eof {
            let end = self.prev_span().end;
            Span { start: end, end }
        } else {
            t.span
        };
        Diagnostic::error("V0102", message).at(self.file, span, label)
    }

    fn expected(&self, what: &str) -> Diagnostic {
        let found = self.peek();
        let found_text = if matches!(found, Tk::Ident) { format!("`{}`", self.text(self.tok())) } else { found.describe().to_string() };
        self.err_here(format!("expected {what}, found {found_text}"), format!("expected {what}"))
    }

    fn expect(&mut self, kind: Tk, what: &str) -> PResult<Token> {
        if self.at(kind) { Ok(self.bump()) } else { Err(self.expected(what)) }
    }

    fn ident(&mut self, what: &str) -> PResult<Ident> {
        if self.at(Tk::Ident) {
            let t = self.bump();
            Ok(Ident { name: self.text(t).to_string(), span: t.span })
        } else if self.peek().is_keyword() && !matches!(self.peek(), Tk::True | Tk::False | Tk::None | Tk::Null | Tk::SelfKw) {
            let t = self.tok();
            Err(self
                .err_here(format!("expected {what}, found keyword {}", t.kind.describe()), "reserved keyword")
                .help("keywords cannot be used as names; choose another name"))
        } else {
            Err(self.expected(what))
        }
    }

    /// Accepts contextual keywords (`init`, `test`, ...) as plain names where a member name is expected.
    fn name_or_keyword(&mut self, what: &str) -> PResult<Ident> {
        if self.at(Tk::Ident)
            || matches!(
                self.peek(),
                Tk::Init
                    | Tk::Deinit
                    | Tk::Test
                    | Tk::Type
                    | Tk::Spawn
                    | Tk::Await
                    | Tk::Region
                    | Tk::Claim
                    | Tk::Fail
                    | Tk::Defer
                    | Tk::Property
                    | Tk::Assert
                    | Tk::Compile
                    | Tk::Ref
                    | Tk::Own
            )
        {
            let t = self.bump();
            Ok(Ident { name: self.text(t).to_string(), span: t.span })
        } else {
            self.ident(what)
        }
    }

    fn ignore_nl(&self) -> bool {
        *self.nl_stack.last().unwrap_or(&false)
    }

    fn with_nl<T>(&mut self, ignore: bool, f: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        self.nl_stack.push(ignore);
        let r = f(self);
        self.nl_stack.pop();
        r
    }

    fn enter(&mut self) -> PResult<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err_here("nesting is too deep", "the parser limit is 200 levels"));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    /// The current token starts on a new line (or the input ended / a block closes).
    fn at_stmt_end(&self) -> bool {
        let t = self.tok();
        t.nl_before() || matches!(t.kind, Tk::RBracket | Tk::Semi | Tk::Eof)
    }

    fn end_stmt(&mut self) -> PResult<()> {
        if self.eat(Tk::Semi) {
            return Ok(());
        }
        if self.at_stmt_end() {
            return Ok(());
        }
        Err(self.expected("a line break or `;` after the statement"))
    }

    fn doc_comments(&mut self) -> Option<String> {
        let mut doc = String::new();
        while self.at(Tk::DocComment) {
            let t = self.bump();
            let text = self.text(t);
            let line = text.trim_start_matches('/');
            let line = line.strip_prefix(' ').unwrap_or(line);
            if !doc.is_empty() {
                doc.push('\n');
            }
            doc.push_str(line.trim_end());
        }
        (!doc.is_empty()).then_some(doc)
    }

    /// Skips to the next line that starts an item, after a syntax error.
    fn recover_item(&mut self) {
        let mut depth: i32 = 0;
        let start = self.pos;
        while !self.at(Tk::Eof) {
            let t = self.tok();
            if self.pos > start && depth <= 0 && t.nl_before() && is_item_start(t.kind) {
                return;
            }
            match t.kind {
                Tk::LParen | Tk::LBracket => depth += 1,
                Tk::RParen | Tk::RBracket => depth -= 1,
                _ => {}
            }
            self.bump();
        }
    }

    // ----- file and items -----------------------------------------------

    fn file(&mut self) -> File {
        let mut file = File { module: None, doc: None, uses: Vec::new(), items: Vec::new() };
        let doc = self.doc_comments();
        if self.at(Tk::Module) {
            let start = self.bump().span;
            match self.dotted_path("module name") {
                Ok(path) => {
                    let span = start.to(self.prev_span());
                    file.module = Some((path, span));
                    file.doc = doc.clone();
                    if let Err(e) = self.end_stmt() {
                        self.errors.push(e);
                    }
                }
                Err(e) => {
                    self.errors.push(e);
                    self.recover_item();
                }
            }
        }
        let mut pending_doc = if file.module.is_some() { None } else { doc };
        loop {
            let doc = self.doc_comments().or(pending_doc.take());
            if self.at(Tk::Eof) {
                break;
            }
            if self.at(Tk::Use) || self.at(Tk::Using) {
                match self.use_decl() {
                    Ok(u) => file.uses.push(u),
                    Err(e) => {
                        self.errors.push(e);
                        self.recover_item();
                    }
                }
                continue;
            }
            match self.item(doc) {
                Ok(item) => file.items.push(item),
                Err(e) => {
                    self.errors.push(e);
                    self.recover_item();
                }
            }
            if self.errors.len() > 50 {
                break;
            }
        }
        file
    }

    fn dotted_path(&mut self, what: &str) -> PResult<Vec<Ident>> {
        let mut path = vec![self.ident(what)?];
        while self.at(Tk::Dot) && self.tok_at(1).kind == Tk::Ident {
            self.bump();
            path.push(self.ident(what)?);
        }
        Ok(path)
    }

    fn use_decl(&mut self) -> PResult<Use> {
        let dependency = self.at(Tk::Use);
        let start = self.bump().span;
        let path = self.dotted_path("module path")?;
        let mut alias = None;
        let mut names = Vec::new();
        if self.eat(Tk::As) {
            alias = Some(self.ident("alias name")?);
        } else if self.at(Tk::LBracket) && !self.tok().nl_before() {
            self.bump();
            self.with_nl(true, |p| {
                while !p.at(Tk::RBracket) {
                    names.push(p.ident("imported name")?);
                    if !p.eat(Tk::Comma) {
                        break;
                    }
                }
                Ok(())
            })?;
            self.expect(Tk::RBracket, "`]` to close the import list")?;
        }
        let span = start.to(self.prev_span());
        self.end_stmt()?;
        Ok(Use { dependency, path, alias, names, span })
    }

    fn visibility(&mut self) -> Vis {
        match self.peek() {
            Tk::Public => {
                self.bump();
                Vis::Public
            }
            Tk::Private => {
                self.bump();
                Vis::Private
            }
            Tk::Internal => {
                self.bump();
                Vis::Internal
            }
            _ => Vis::Default,
        }
    }

    fn item(&mut self, doc: Option<String>) -> PResult<Item> {
        self.enter()?;
        let r = self.item_inner(doc);
        self.leave();
        r
    }

    fn item_inner(&mut self, doc: Option<String>) -> PResult<Item> {
        let start = self.tok().span;
        let vis = self.visibility();
        let mut flags = FuncFlags::default();
        loop {
            match self.peek() {
                Tk::Extern if self.peek_at(1) == Tk::Type => {
                    self.bump();
                    self.bump();
                    let mut decl = self.type_decl_rest(start)?;
                    decl.is_extern = true;
                    return Ok(Item { kind: ItemKind::Type(decl), vis, doc, span: start.to(self.prev_span()) });
                }
                Tk::Extern => {
                    self.bump();
                    flags.is_extern = true;
                    if self.at(Tk::Str) {
                        let t = self.bump();
                        flags.symbol = Some(self.string_value(t));
                    }
                }
                Tk::Export => {
                    self.bump();
                    flags.is_export = true;
                    if self.at(Tk::Str) {
                        let t = self.bump();
                        flags.symbol = Some(self.string_value(t));
                    }
                }
                Tk::Unsafe if self.peek_at(1) != Tk::LBracket => {
                    self.bump();
                    flags.is_unsafe = true;
                }
                _ => break,
            }
        }
        let kind = match self.peek() {
            Tk::Func => ItemKind::Func(self.func(flags)?),
            _ if flags.is_extern || flags.is_export || flags.is_unsafe => {
                return Err(self.expected("`func` after the function modifiers"));
            }
            Tk::Type => {
                self.bump();
                ItemKind::Type(self.type_decl_rest(start)?)
            }
            Tk::Enum => ItemKind::Enum(self.enum_decl()?),
            Tk::Interface => ItemKind::Interface(self.interface_decl()?),
            Tk::Impl => ItemKind::Impl(self.impl_decl()?),
            Tk::Alias => {
                self.bump();
                let name = self.ident("alias name")?;
                let generics = self.generic_params()?;
                self.expect(Tk::Eq, "`=` in alias declaration")?;
                let ty = self.ty()?;
                self.end_stmt()?;
                ItemKind::Alias { name, generics, ty }
            }
            Tk::Const => {
                self.bump();
                let name = self.ident("constant name")?;
                let ty = if self.eat(Tk::Colon) { Some(self.ty()?) } else { None };
                self.expect(Tk::Eq, "`=` and a value for the constant")?;
                let value = self.expr()?;
                self.end_stmt()?;
                ItemKind::Const { name, ty, value }
            }
            Tk::Var => {
                self.bump();
                let name = self.ident("variable name")?;
                self.expect(Tk::Colon, "`:` and a type (global variables need an explicit type)")?;
                let ty = self.ty()?;
                let value = if self.eat(Tk::Eq) { Some(self.expr()?) } else { None };
                self.end_stmt()?;
                ItemKind::Var { name, ty, value }
            }
            Tk::Compile => self.compile_item()?,
            Tk::Assert => {
                self.bump();
                let cond = self.expr()?;
                let message = if self.eat(Tk::Comma) {
                    let t = self.expect(Tk::Str, "a message string")?;
                    Some(self.string_value(t))
                } else {
                    None
                };
                self.end_stmt()?;
                ItemKind::StaticAssert { cond, message }
            }
            Tk::Test => {
                self.bump();
                let t = self.expect(Tk::Str, "a test name string")?;
                let name = self.string_value(t);
                let body = self.block()?;
                ItemKind::Test { name, body }
            }
            _ => {
                let mut d = self.expected("a declaration (`func`, `type`, `enum`, `interface`, `impl`, `const`, `alias`, `use`)");
                if self.at(Tk::Ident) && self.text(self.tok()) == "let" {
                    d = d.help("Vanta declares locals by assignment inside functions: `name = value`, or `mut name = value`");
                }
                return Err(d);
            }
        };
        Ok(Item { kind, vis, doc, span: start.to(self.prev_span()) })
    }

    fn compile_item(&mut self) -> PResult<ItemKind> {
        self.bump();
        if self.eat(Tk::When) {
            let cond = self.paren_cond()?;
            let then = self.item_block()?;
            let otherwise = if self.eat(Tk::Else) { self.compile_else_items()? } else { Vec::new() };
            return Ok(ItemKind::CompileWhen { cond, then, otherwise });
        }
        Ok(ItemKind::Compile(self.item_block()?))
    }

    fn compile_else_items(&mut self) -> PResult<Vec<Item>> {
        if self.at(Tk::When) {
            let start = self.tok().span;
            self.bump();
            let cond = self.paren_cond()?;
            let then = self.item_block()?;
            let otherwise = if self.eat(Tk::Else) { self.compile_else_items()? } else { Vec::new() };
            Ok(vec![Item { kind: ItemKind::CompileWhen { cond, then, otherwise }, vis: Vis::Default, doc: None, span: start.to(self.prev_span()) }])
        } else {
            self.item_block()
        }
    }

    fn item_block(&mut self) -> PResult<Vec<Item>> {
        self.expect(Tk::LBracket, "`[`")?;
        let mut items = Vec::new();
        self.with_nl(false, |p| {
            loop {
                let doc = p.doc_comments();
                if p.at(Tk::RBracket) || p.at(Tk::Eof) {
                    break;
                }
                items.push(p.item(doc)?);
            }
            Ok(())
        })?;
        self.expect(Tk::RBracket, "`]` to close the block")?;
        Ok(items)
    }

    fn string_value(&self, t: Token) -> String {
        let text = self.text(t);
        unescape(&text[1..text.len() - 1])
    }

    fn generic_params(&mut self) -> PResult<Vec<GenericParam>> {
        let mut params = Vec::new();
        if !(self.at(Tk::LBracket) && self.tok().joined()) {
            return Ok(params);
        }
        self.bump();
        self.with_nl(true, |p| {
            loop {
                let name = p.ident("generic parameter name")?;
                let kind = if p.eat(Tk::Colon) {
                    if p.eat(Tk::Type) {
                        GenericKind::Type(Vec::new())
                    } else {
                        let first = p.ty()?;
                        let is_const = matches!(&first.kind, TypeExprKind::Path { path, args: None } if path.len() == 1 && PRIMITIVE_CONST_TYPES.contains(&path[0].name.as_str()));
                        if is_const {
                            GenericKind::Const(first)
                        } else {
                            let mut bounds = vec![first];
                            while p.eat(Tk::Plus) {
                                bounds.push(p.ty()?);
                            }
                            GenericKind::Type(bounds)
                        }
                    }
                } else {
                    GenericKind::Type(Vec::new())
                };
                params.push(GenericParam { name, kind });
                if !p.eat(Tk::Comma) || p.at(Tk::RBracket) {
                    break;
                }
            }
            Ok(())
        })?;
        self.expect(Tk::RBracket, "`]` to close the generic parameters")?;
        Ok(params)
    }

    fn func(&mut self, flags: FuncFlags) -> PResult<Func> {
        let start = self.expect(Tk::Func, "`func`")?.span;
        let name = self.name_or_keyword("function name")?;
        self.func_rest(start, name, flags)
    }

    fn func_rest(&mut self, start: Span, name: Ident, flags: FuncFlags) -> PResult<Func> {
        let generics = self.generic_params()?;
        self.expect(Tk::LParen, "`(` to start the parameter list")?;
        let mut receiver = None;
        let mut params = Vec::new();
        self.with_nl(true, |p| {
            while !p.at(Tk::RParen) {
                let mode_start = p.tok().span;
                let mode = if p.eat(Tk::Mut) {
                    ParamMode::Mut
                } else if p.eat(Tk::Own) {
                    ParamMode::Own
                } else {
                    ParamMode::Borrow
                };
                if p.at(Tk::SelfKw) {
                    let s = p.bump().span;
                    if receiver.is_some() || !params.is_empty() {
                        return Err(Diagnostic::error("V0103", "`self` must be the first parameter").at(p.file, s, "move `self` first"));
                    }
                    receiver = Some((mode, mode_start.to(s)));
                } else {
                    let mut names = vec![p.ident("parameter name")?];
                    while p.at(Tk::Comma) && p.peek_at(1) == Tk::Ident && matches!(p.peek_at(2), Tk::Comma | Tk::Colon) {
                        p.bump();
                        names.push(p.ident("parameter name")?);
                    }
                    p.expect(Tk::Colon, "`:` and the parameter type")?;
                    let ty = p.ty()?;
                    for n in names {
                        let span = n.span.to(ty.span);
                        params.push(Param { name: n, ty: ty.clone(), mode, span });
                    }
                }
                if !p.eat(Tk::Comma) {
                    break;
                }
            }
            Ok(())
        })?;
        self.expect(Tk::RParen, "`)` to close the parameter list")?;
        let mut ret = None;
        let mut error = None;
        if self.eat(Tk::Arrow) {
            ret = Some(self.ty()?);
            if self.at(Tk::Bang) && !self.tok().nl_before() {
                self.bump();
                error = Some(self.ty()?);
            }
        }
        let contracts = self.contracts()?;
        let mut body = None;
        if self.at(Tk::Eq) {
            self.bump();
            body = Some(Body::Expr(self.expr()?));
        } else if self.at(Tk::LBracket) && !self.tok().joined() {
            body = Some(Body::Block(self.block()?));
        } else if self.at(Tk::When) {
            body = Some(Body::Block(self.rules()?));
        }
        let tactics = self.tactics()?;
        if body.is_none() || matches!(body, Some(Body::Expr(_))) {
            self.end_stmt()?;
        }
        Ok(Func { name, generics, receiver, params, ret, error, contracts, body, tactics, flags, span: start.to(self.prev_span()) })
    }

    /// Ordered rules after a signature, one per line:
    ///     when cond: value
    ///     else: value
    /// The first true condition gives the result. Lowered to
    /// `when (cond) [ return value ] ... return value`.
    fn rules(&mut self) -> PResult<Block> {
        let start = self.tok().span;
        let mut stmts = Vec::new();
        while self.at(Tk::When) {
            let wspan = self.bump().span;
            let cond = self.with_nl(true, |p| p.expr_until_colon())?;
            self.expect(Tk::Colon, "`:` and the rule's result")?;
            let value = self.expr()?;
            let vspan = value.span;
            let then = Block { stmts: vec![Stmt { kind: StmtKind::Return(Some(value)), span: vspan }], span: vspan };
            stmts.push(Stmt { kind: StmtKind::When { cond, then, otherwise: None }, span: wspan.to(vspan) });
            if !self.at_stmt_end() {
                return Err(self.expected("a line break after the rule"));
            }
        }
        if !self.at(Tk::Else) {
            return Err(self.expected("`else:` and the result when no rule matches").help("ordered rules end with `else: value`"));
        }
        let espan = self.bump().span;
        self.expect(Tk::Colon, "`:` after `else`")?;
        let value = self.expr()?;
        let span = espan.to(value.span);
        stmts.push(Stmt { kind: StmtKind::Return(Some(value)), span });
        Ok(Block { stmts, span: start.to(self.prev_span()) })
    }

    /// A rule condition: an expression that stops before the `:` of the rule.
    fn expr_until_colon(&mut self) -> PResult<Expr> {
        self.expr()
    }

    fn contracts(&mut self) -> PResult<Vec<Contract>> {
        let mut contracts = Vec::new();
        loop {
            let kind = match self.peek() {
                Tk::Require => ContractKind::Require,
                Tk::Ensure => ContractKind::Ensure,
                _ => break,
            };
            let start = self.bump().span;
            let cond = self.expr()?;
            contracts.push(Contract { kind, span: start.to(cond.span), cond });
        }
        Ok(contracts)
    }

    fn tactics(&mut self) -> PResult<Vec<Tactic>> {
        let mut tactics = Vec::new();
        if !self.eat(Tk::By) {
            return Ok(tactics);
        }
        if self.at(Tk::LBracket) {
            self.bump();
            self.with_nl(true, |p| {
                while !p.at(Tk::RBracket) {
                    tactics.push(p.tactic()?);
                    if !p.eat(Tk::Comma) {
                        break;
                    }
                }
                Ok(())
            })?;
            self.expect(Tk::RBracket, "`]` to close the tactic list")?;
        } else {
            tactics.push(self.tactic()?);
        }
        Ok(tactics)
    }

    fn tactic(&mut self) -> PResult<Tactic> {
        let name = self.name_or_keyword("tactic name (inline, noinline, simd, parallel, reduce, unroll, hot, cold, fuse)")?;
        let mut span = name.span;
        let arg = if self.at(Tk::LParen) && self.tok().joined() {
            self.bump();
            let e = self.with_nl(true, |p| p.expr())?;
            span = span.to(self.expect(Tk::RParen, "`)`")?.span);
            Some(e)
        } else {
            None
        };
        Ok(Tactic { name, arg, span })
    }

    fn type_decl_rest(&mut self, start: Span) -> PResult<TypeDecl> {
        let name = self.ident("type name")?;
        let generics = self.generic_params()?;
        let mut components = Vec::new();
        let mut kind = TypeDeclKind::Struct;
        if self.eat(Tk::Eq) {
            if self.at(Tk::Ident) && self.text(self.tok()) == "distinct" {
                self.bump();
                kind = TypeDeclKind::Distinct(self.ty()?);
            } else {
                components.push(self.ty()?);
                if !self.at(Tk::With) {
                    return Err(self
                        .expected("`with` in a composite type")
                        .help("write `alias Name = T` for another name for a type, or `type Name = distinct T` for a new type with the same representation"));
                }
                while self.eat(Tk::With) {
                    components.push(self.ty()?);
                }
                kind = TypeDeclKind::Composite;
            }
        } else if self.eat(Tk::With) {
            loop {
                components.push(self.ty()?);
                if !self.eat(Tk::Comma) && !self.eat(Tk::With) {
                    break;
                }
            }
        }
        let contracts = self.contracts()?;
        let mut members = Vec::new();
        let needs_body = matches!(kind, TypeDeclKind::Struct);
        if self.at(Tk::LBracket) && !self.tok().joined() {
            members = self.members()?;
        } else if needs_body {
            return Err(self.expected("`[` to start the type body"));
        } else {
            self.end_stmt()?;
        }
        let _ = start;
        Ok(TypeDecl { name, generics, components, contracts, members, kind, is_extern: false })
    }

    fn members(&mut self) -> PResult<Vec<Member>> {
        self.expect(Tk::LBracket, "`[`")?;
        let mut members = Vec::new();
        self.with_nl(false, |p| {
            loop {
                let doc = p.doc_comments();
                if p.at(Tk::RBracket) || p.at(Tk::Eof) {
                    break;
                }
                members.push(p.member(doc)?);
                p.eat(Tk::Comma);
            }
            Ok(())
        })?;
        self.expect(Tk::RBracket, "`]` to close the type body")?;
        Ok(members)
    }

    fn member(&mut self, doc: Option<String>) -> PResult<Member> {
        self.enter()?;
        let r = self.member_inner(doc);
        self.leave();
        r
    }

    fn member_inner(&mut self, doc: Option<String>) -> PResult<Member> {
        let start = self.tok().span;
        let vis = self.visibility();
        let mut flags = FuncFlags::default();
        loop {
            match self.peek() {
                Tk::Static => {
                    self.bump();
                    flags.is_static = true;
                }
                Tk::Unsafe => {
                    self.bump();
                    flags.is_unsafe = true;
                }
                _ => break,
            }
        }
        let kind = match self.peek() {
            Tk::Func => MemberKind::Method(self.func(flags)?),
            Tk::Init => {
                let t = self.bump();
                let name = Ident { name: "init".into(), span: t.span };
                MemberKind::Init(self.func_rest(t.span, name, flags)?)
            }
            Tk::Deinit => {
                self.bump();
                MemberKind::Deinit(self.block()?)
            }
            Tk::Property => {
                self.bump();
                let name = self.ident("property name")?;
                self.expect(Tk::Colon, "`:` and the property type")?;
                let ty = self.ty()?;
                let mut get = None;
                let mut set = None;
                self.expect(Tk::LBracket, "`[` with `get` and/or `set`")?;
                self.with_nl(false, |p| {
                    while !p.at(Tk::RBracket) && !p.at(Tk::Eof) {
                        let word = p.ident("`get` or `set`")?;
                        match word.name.as_str() {
                            "get" => {
                                if p.eat(Tk::Eq) {
                                    get = Some(Body::Expr(p.expr()?));
                                    p.end_stmt()?;
                                } else {
                                    get = Some(Body::Block(p.block()?));
                                }
                            }
                            "set" => {
                                p.expect(Tk::LParen, "`(` and the setter's parameter name")?;
                                let param = p.ident("setter parameter name")?;
                                p.expect(Tk::RParen, "`)`")?;
                                set = Some((param, p.block()?));
                            }
                            _ => {
                                return Err(Diagnostic::error("V0102", format!("expected `get` or `set`, found `{}`", word.name)).at(
                                    p.file,
                                    word.span,
                                    "unknown accessor",
                                ));
                            }
                        }
                    }
                    Ok(())
                })?;
                self.expect(Tk::RBracket, "`]` to close the property")?;
                MemberKind::Property { name, ty, get, set }
            }
            Tk::Ident => {
                if flags.is_static || flags.is_unsafe {
                    return Err(self.expected("`func` after `static`"));
                }
                let name = self.ident("field name")?;
                self.expect(Tk::Colon, "`:` and the field type")?;
                let ty = self.ty()?;
                let default = if self.eat(Tk::Eq) { Some(self.expr()?) } else { None };
                MemberKind::Field { name, ty, default }
            }
            _ => return Err(self.expected("a field, `func`, `init`, `deinit` or `property`")),
        };
        Ok(Member { vis, doc, kind, span: start.to(self.prev_span()) })
    }

    fn enum_decl(&mut self) -> PResult<EnumDecl> {
        self.bump();
        let name = self.ident("enum name")?;
        let generics = self.generic_params()?;
        let repr = if self.eat(Tk::Colon) { Some(self.ty()?) } else { None };
        self.expect(Tk::LBracket, "`[` to start the enum body")?;
        let mut variants = Vec::new();
        let mut members = Vec::new();
        self.with_nl(false, |p| {
            loop {
                let doc = p.doc_comments();
                if p.at(Tk::RBracket) || p.at(Tk::Eof) {
                    break;
                }
                if matches!(p.peek(), Tk::Func | Tk::Public | Tk::Private | Tk::Internal | Tk::Static) {
                    members.push(p.member(doc)?);
                    continue;
                }
                let vname = p.ident("variant name")?;
                let mut fields = Vec::new();
                let mut value = None;
                if p.at(Tk::LParen) {
                    p.bump();
                    p.with_nl(true, |p| {
                        while !p.at(Tk::RParen) {
                            if p.at(Tk::Ident) && p.peek_at(1) == Tk::Colon {
                                let f = p.ident("field name")?;
                                p.bump();
                                fields.push((Some(f), p.ty()?));
                            } else {
                                fields.push((None, p.ty()?));
                            }
                            if !p.eat(Tk::Comma) {
                                break;
                            }
                        }
                        Ok(())
                    })?;
                    p.expect(Tk::RParen, "`)`")?;
                } else if p.eat(Tk::Eq) {
                    value = Some(p.expr()?);
                }
                let span = vname.span.to(p.prev_span());
                variants.push(Variant { name: vname, fields, value, span });
                if !p.eat(Tk::Comma) && !p.at_stmt_end() {
                    return Err(p.expected("a line break or `,` between variants"));
                }
            }
            Ok(())
        })?;
        self.expect(Tk::RBracket, "`]` to close the enum")?;
        Ok(EnumDecl { name, generics, repr, variants, members })
    }

    fn interface_decl(&mut self) -> PResult<InterfaceDecl> {
        self.bump();
        let name = self.ident("interface name")?;
        let generics = self.generic_params()?;
        self.expect(Tk::LBracket, "`[` to start the interface body")?;
        let mut methods = Vec::new();
        self.with_nl(false, |p| {
            loop {
                let _doc = p.doc_comments();
                if p.at(Tk::RBracket) || p.at(Tk::Eof) {
                    break;
                }
                let mut flags = FuncFlags::default();
                if p.eat(Tk::Static) {
                    flags.is_static = true;
                }
                methods.push(p.func(flags)?);
            }
            Ok(())
        })?;
        self.expect(Tk::RBracket, "`]` to close the interface")?;
        Ok(InterfaceDecl { name, generics, methods })
    }

    fn impl_decl(&mut self) -> PResult<ImplDecl> {
        self.bump();
        let generics = self.generic_params()?;
        let interface = self.ty()?;
        self.expect(Tk::For, "`for` and the implementing type")?;
        let target = self.ty()?;
        self.expect(Tk::LBracket, "`[` to start the implementation")?;
        let mut methods = Vec::new();
        self.with_nl(false, |p| {
            loop {
                let _doc = p.doc_comments();
                if p.at(Tk::RBracket) || p.at(Tk::Eof) {
                    break;
                }
                let _vis = p.visibility();
                let mut flags = FuncFlags::default();
                if p.eat(Tk::Static) {
                    flags.is_static = true;
                }
                methods.push(p.func(flags)?);
            }
            Ok(())
        })?;
        self.expect(Tk::RBracket, "`]` to close the implementation")?;
        Ok(ImplDecl { generics, interface, target, methods })
    }

    // ----- types ---------------------------------------------------------

    fn ty(&mut self) -> PResult<TypeExpr> {
        self.enter()?;
        let r = self.ty_inner();
        self.leave();
        r
    }

    fn ty_inner(&mut self) -> PResult<TypeExpr> {
        let start = self.tok().span;
        let mut ty = match self.peek() {
            Tk::Func => {
                self.bump();
                self.expect(Tk::LParen, "`(`")?;
                let mut params = Vec::new();
                self.with_nl(true, |p| {
                    while !p.at(Tk::RParen) {
                        params.push(p.ty()?);
                        if !p.eat(Tk::Comma) {
                            break;
                        }
                    }
                    Ok(())
                })?;
                self.expect(Tk::RParen, "`)`")?;
                let ret = if self.eat(Tk::Arrow) { Some(Box::new(self.ty()?)) } else { None };
                TypeExpr { kind: TypeExprKind::Func { params, ret }, span: start.to(self.prev_span()) }
            }
            Tk::Ref => {
                // `ref[T]`
                let t = self.bump();
                let ident = Ident { name: "ref".into(), span: t.span };
                self.path_type_rest(vec![ident])?
            }
            Tk::Ident => {
                let path = self.dotted_path("type name")?;
                if path.len() == 1 && path[0].name == "Self" {
                    TypeExpr { kind: TypeExprKind::SelfType, span: path[0].span }
                } else {
                    self.path_type_rest(path)?
                }
            }
            _ => return Err(self.expected("a type")),
        };
        // Array suffixes and optional markers.
        loop {
            if self.at(Tk::LBracket) && self.tok().joined() {
                self.bump();
                let len = self.with_nl(true, |p| p.expr())?;
                self.expect(Tk::RBracket, "`]` after the array length")?;
                ty = TypeExpr { kind: TypeExprKind::Array { elem: Box::new(ty), len: Box::new(len) }, span: start.to(self.prev_span()) };
            } else if self.at(Tk::Question) && self.tok().joined() {
                self.bump();
                ty = TypeExpr { kind: TypeExprKind::Optional(Box::new(ty)), span: start.to(self.prev_span()) };
            } else {
                break;
            }
        }
        Ok(ty)
    }

    fn path_type_rest(&mut self, path: Vec<Ident>) -> PResult<TypeExpr> {
        let start = path[0].span;
        let mut args = None;
        if self.at(Tk::LBracket) && self.tok().joined() {
            self.bump();
            let mut list = Vec::new();
            self.with_nl(true, |p| {
                while !p.at(Tk::RBracket) {
                    list.push(p.type_arg()?);
                    if !p.eat(Tk::Comma) {
                        break;
                    }
                }
                Ok(())
            })?;
            self.expect(Tk::RBracket, "`]` to close the type arguments")?;
            args = Some(list);
        }
        Ok(TypeExpr { kind: TypeExprKind::Path { path, args }, span: start.to(self.prev_span()) })
    }

    /// A generic argument or array length: a type, or a constant expression.
    fn type_arg(&mut self) -> PResult<TypeArg> {
        match self.peek() {
            Tk::Ident | Tk::Func | Tk::Ref => {
                // Parse as a type, then reinterpret as an expression if an operator follows.
                let save = self.pos;
                let ty = self.ty()?;
                if is_binary_operator(self.peek()) || self.at(Tk::LParen) || self.at(Tk::Dot) {
                    self.pos = save;
                    return Ok(TypeArg::Expr(self.expr()?));
                }
                Ok(TypeArg::Type(ty))
            }
            _ => Ok(TypeArg::Expr(self.expr()?)),
        }
    }

    // ----- statements ----------------------------------------------------

    fn block(&mut self) -> PResult<Block> {
        let open = self.tok();
        if open.kind != Tk::LBracket {
            return Err(self.expected("`[` to start a block"));
        }
        self.bump();
        let mut stmts = Vec::new();
        self.enter()?;
        let r = self.with_nl(false, |p| {
            loop {
                while p.eat(Tk::Semi) {}
                if p.at(Tk::RBracket) || p.at(Tk::Eof) {
                    break;
                }
                stmts.push(p.stmt()?);
            }
            Ok(())
        });
        self.leave();
        r?;
        if !self.at(Tk::RBracket) {
            return Err(Diagnostic::error("V0104", "unclosed block").at(self.file, open.span, "this `[` is never closed").help("add `]` to close the block"));
        }
        let close = self.bump();
        Ok(Block { stmts, span: open.span.to(close.span) })
    }

    fn paren_cond(&mut self) -> PResult<Expr> {
        if !self.at(Tk::LParen) {
            return Err(self.expected("`(` around the condition").help("conditions are written in parentheses: `when (x > 0) [ ... ]`"));
        }
        self.bump();
        let e = self.with_nl(true, |p| p.expr())?;
        self.expect(Tk::RParen, "`)` to close the condition")?;
        Ok(e)
    }

    fn stmt(&mut self) -> PResult<Stmt> {
        self.enter()?;
        let r = self.stmt_inner();
        self.leave();
        r
    }

    fn stmt_inner(&mut self) -> PResult<Stmt> {
        let start = self.tok().span;
        let kind = match self.peek() {
            Tk::Return => {
                self.bump();
                let value = if self.at_stmt_end() { None } else { Some(self.expr()?) };
                self.end_stmt()?;
                StmtKind::Return(value)
            }
            Tk::Yield => {
                self.bump();
                let v = self.expr()?;
                self.end_stmt()?;
                StmtKind::Yield(v)
            }
            Tk::Fail => {
                self.bump();
                let v = self.expr()?;
                self.end_stmt()?;
                StmtKind::Fail(v)
            }
            Tk::Break => {
                self.bump();
                self.end_stmt()?;
                StmtKind::Break
            }
            Tk::Continue => {
                self.bump();
                self.end_stmt()?;
                StmtKind::Continue
            }
            Tk::Defer => {
                self.bump();
                let inner = if self.at(Tk::LBracket) {
                    let b = self.block()?;
                    let span = b.span;
                    Stmt { kind: StmtKind::Block(b), span }
                } else {
                    self.stmt()?
                };
                StmtKind::Defer(Box::new(inner))
            }
            Tk::When => self.when_stmt()?,
            Tk::While => {
                self.bump();
                let cond = self.paren_cond()?;
                let body = self.block()?;
                let tactics = self.tactics()?;
                StmtKind::While { cond, body, tactics }
            }
            Tk::Each => {
                self.bump();
                let mut by_ref = self.eat(Tk::Ref);
                let first = self.ident("loop variable name")?;
                let (index, value) = if self.eat(Tk::Comma) {
                    // `each i, ref x in ...` is the same as `each ref i, x in ...`.
                    by_ref |= self.eat(Tk::Ref);
                    (Some(first), self.ident("loop value name")?)
                } else {
                    (None, first)
                };
                self.expect(Tk::In, "`in`")?;
                let iter = self.expr()?;
                let body = self.block()?;
                let tactics = self.tactics()?;
                StmtKind::Each { binding: EachBinding { by_ref, index, value }, iter, body, tactics }
            }
            Tk::Claim => {
                self.bump();
                let mutable = self.eat(Tk::Mut);
                let mut targets = vec![self.expr()?];
                while self.eat(Tk::Comma) {
                    targets.push(self.expr()?);
                }
                let body = self.block()?;
                StmtKind::Claim { mutable, targets, body }
            }
            Tk::Region => {
                self.bump();
                let name = self.ident("region name")?;
                let body = self.block()?;
                let output = if self.eat(Tk::Arrow) { Some(self.ident("region output name")?) } else { None };
                let tactics = self.tactics()?;
                StmtKind::Region { name, body, output, tactics }
            }
            Tk::Unsafe => {
                self.bump();
                StmtKind::Unsafe(self.block()?)
            }
            Tk::Assert => {
                self.bump();
                let cond = self.expr()?;
                let message = if self.eat(Tk::Comma) { Some(self.expr()?) } else { None };
                self.end_stmt()?;
                StmtKind::Assert { cond, message }
            }
            Tk::Compile => {
                self.bump();
                if self.eat(Tk::When) {
                    let cond = self.paren_cond()?;
                    let then = self.block()?;
                    let otherwise = if self.eat(Tk::Else) { Some(self.block()?) } else { None };
                    StmtKind::CompileWhen { cond, then, otherwise }
                } else {
                    StmtKind::Compile(self.block()?)
                }
            }
            Tk::Const => {
                self.bump();
                let name = self.ident("constant name")?;
                let ty = if self.eat(Tk::Colon) { Some(self.ty()?) } else { None };
                self.expect(Tk::Eq, "`=` and a value")?;
                let value = self.expr()?;
                self.end_stmt()?;
                StmtKind::Const { name, ty, value }
            }
            Tk::LBracket => StmtKind::Block(self.block()?),
            Tk::Ident if self.text(self.tok()) == "task" && self.peek_at(1) == Tk::Ident && self.peek_at(2) == Tk::Eq => {
                self.bump();
                let name = self.ident("task name")?;
                self.bump();
                let value = self.expr()?;
                self.end_stmt()?;
                StmtKind::Task { name, value }
            }
            Tk::Ident if self.peek_at(1) == Tk::Colon => {
                let name = self.ident("variable name")?;
                self.bump();
                let ty = self.ty()?;
                let value = if self.eat(Tk::Eq) { Some(self.expr()?) } else { None };
                self.end_stmt()?;
                StmtKind::Decl { name, ty: Some(ty), value, mutable: false }
            }
            Tk::Mut if self.peek_at(1) == Tk::Ident => {
                self.bump();
                let name = self.ident("variable name")?;
                let ty = if self.eat(Tk::Colon) { Some(self.ty()?) } else { None };
                let value = if self.eat(Tk::Eq) {
                    Some(self.expr()?)
                } else if ty.is_none() {
                    return Err(self.expected("`=` and a value, or `:` and a type"));
                } else {
                    None
                };
                self.end_stmt()?;
                StmtKind::Decl { name, ty, value, mutable: true }
            }
            Tk::Ident if self.text(self.tok()) == "let" && self.peek_at(1) == Tk::Ident => {
                return Err(self
                    .err_here("`let` is not a Vanta keyword", "remove `let`")
                    .help("declare a local by assigning to a new name: `count = 0`, or `mut count = 0` if it changes"));
            }
            _ => {
                let target = self.expr()?;
                let op = match self.peek() {
                    Tk::Eq => Some(AssignOp::Set),
                    Tk::PlusEq => Some(AssignOp::Op(BinOp::Add)),
                    Tk::MinusEq => Some(AssignOp::Op(BinOp::Sub)),
                    Tk::StarEq => Some(AssignOp::Op(BinOp::Mul)),
                    Tk::SlashEq => Some(AssignOp::Op(BinOp::Div)),
                    Tk::PercentEq => Some(AssignOp::Op(BinOp::Rem)),
                    Tk::AmpEq => Some(AssignOp::Op(BinOp::BitAnd)),
                    Tk::PipeEq => Some(AssignOp::Op(BinOp::BitOr)),
                    Tk::CaretEq => Some(AssignOp::Op(BinOp::BitXor)),
                    Tk::ShlEq => Some(AssignOp::Op(BinOp::Shl)),
                    Tk::ShrEq => Some(AssignOp::Op(BinOp::Shr)),
                    _ => None,
                };
                if let Some(op) = op {
                    if self.tok().nl_before() {
                        return Err(self.err_here("assignment operator must be on the same line as its target", "move this to the previous line"));
                    }
                    self.bump();
                    let value = self.expr()?;
                    self.end_stmt()?;
                    StmtKind::Assign { target, op, value }
                } else {
                    self.end_stmt()?;
                    StmtKind::Expr(target)
                }
            }
        };
        Ok(Stmt { kind, span: start.to(self.prev_span()) })
    }

    fn when_stmt(&mut self) -> PResult<StmtKind> {
        self.bump();
        let cond = self.paren_cond()?;
        let then = self.block()?;
        let otherwise = if self.eat(Tk::Else) {
            if self.at(Tk::When) {
                let start = self.tok().span;
                let kind = self.when_stmt()?;
                Some(ElseBranch::When(Box::new(Stmt { kind, span: start.to(self.prev_span()) })))
            } else {
                Some(ElseBranch::Block(self.block()?))
            }
        } else {
            None
        };
        Ok(StmtKind::When { cond, then, otherwise })
    }

    // ----- expressions ---------------------------------------------------

    pub fn expr(&mut self) -> PResult<Expr> {
        self.enter()?;
        let r = self.range_expr();
        self.leave();
        r
    }

    fn range_expr(&mut self) -> PResult<Expr> {
        let start = self.tok().span;
        if matches!(self.peek(), Tk::DotDot | Tk::DotDotEq) {
            let inclusive = self.bump().kind == Tk::DotDotEq;
            let hi = if self.range_end() { None } else { Some(Box::new(self.binary(0)?)) };
            return Ok(Expr { kind: ExprKind::Range { lo: None, hi, inclusive }, span: start.to(self.prev_span()) });
        }
        let lo = self.binary(0)?;
        if matches!(self.peek(), Tk::DotDot | Tk::DotDotEq) && (!self.tok().nl_before() || self.ignore_nl()) {
            let inclusive = self.bump().kind == Tk::DotDotEq;
            let hi = if self.range_end() { None } else { Some(Box::new(self.binary(0)?)) };
            return Ok(Expr { kind: ExprKind::Range { lo: Some(Box::new(lo)), hi, inclusive }, span: start.to(self.prev_span()) });
        }
        Ok(lo)
    }

    fn range_end(&self) -> bool {
        matches!(self.peek(), Tk::RBracket | Tk::RParen | Tk::Comma | Tk::Colon | Tk::Eof)
            || (self.at(Tk::LBracket) && !self.tok().joined())
            || (self.tok().nl_before() && !self.ignore_nl())
    }

    fn binary(&mut self, min_prec: u8) -> PResult<Expr> {
        let lhs = self.unary()?;
        self.binary_rest(lhs, min_prec)
    }

    fn binary_rest(&mut self, mut lhs: Expr, min_prec: u8) -> PResult<Expr> {
        loop {
            let t = self.tok();
            if t.nl_before() && !self.ignore_nl() {
                break;
            }
            if t.kind == Tk::Is {
                if 4 < min_prec {
                    break;
                }
                self.bump();
                let pattern = self.pattern()?;
                let span = lhs.span.to(pattern.span);
                lhs = Expr { kind: ExprKind::Is(Box::new(lhs), Box::new(pattern)), span };
                continue;
            }
            if t.kind == Tk::As {
                if 11 < min_prec {
                    break;
                }
                self.bump();
                let ty = self.ty()?;
                let span = lhs.span.to(ty.span);
                lhs = Expr { kind: ExprKind::Cast(Box::new(lhs), ty), span };
                continue;
            }
            let Some((op, prec, right_assoc)) = binary_op(t.kind) else { break };
            if prec < min_prec {
                break;
            }
            self.bump();
            let next = if right_assoc { prec } else { prec + 1 };
            // An operator at the end of a line continues the expression on the next.
            let rhs = self.unary()?;
            let rhs = self.binary_rest(rhs, next)?;
            if op.is_comparison() {
                if let Some((next_op, p2, _)) = binary_op(self.peek()) {
                    if p2 == prec && next_op.is_comparison() && !(self.tok().nl_before() && !self.ignore_nl()) {
                        return Err(self
                            .err_here("comparison operators cannot be chained", "second comparison")
                            .help("combine comparisons with `&&`: `a < b && b < c`"));
                    }
                }
            }
            let span = lhs.span.to(rhs.span);
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), span };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> PResult<Expr> {
        self.enter()?;
        let r = self.unary_inner();
        self.leave();
        r
    }

    fn unary_inner(&mut self) -> PResult<Expr> {
        let start = self.tok().span;
        let op = match self.peek() {
            Tk::Minus => Some(UnOp::Neg),
            Tk::Bang => Some(UnOp::Not),
            Tk::Tilde => Some(UnOp::BitNot),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            let e = self.unary()?;
            let span = start.to(e.span);
            return Ok(Expr { kind: ExprKind::Unary(op, Box::new(e)), span });
        }
        match self.peek() {
            Tk::Try => {
                self.bump();
                let e = self.unary()?;
                let span = start.to(e.span);
                Ok(Expr { kind: ExprKind::Try(Box::new(e)), span })
            }
            Tk::Ref => {
                self.bump();
                let e = self.unary()?;
                let span = start.to(e.span);
                Ok(Expr { kind: ExprKind::Ref(Box::new(e)), span })
            }
            Tk::Ask => self.ask(),
            Tk::Spawn => {
                self.bump();
                let e = self.unary()?;
                let span = start.to(e.span);
                Ok(Expr { kind: ExprKind::Spawn(Box::new(e)), span })
            }
            Tk::Await => {
                self.bump();
                let list = if self.at(Tk::LBracket) {
                    self.bump();
                    let mut items = Vec::new();
                    self.with_nl(true, |p| {
                        while !p.at(Tk::RBracket) {
                            items.push(p.expr()?);
                            if !p.eat(Tk::Comma) {
                                break;
                            }
                        }
                        Ok(())
                    })?;
                    self.expect(Tk::RBracket, "`]`")?;
                    items
                } else {
                    vec![self.unary()?]
                };
                Ok(Expr { kind: ExprKind::Await(list), span: start.to(self.prev_span()) })
            }
            _ => self.postfix(),
        }
    }

    /// `ask f(x) else [ ... ]`: the value of a call that can fail, or else the block,
    /// where `error` is the failure. The block must leave (`return`, `fail`, `break`,
    /// `continue`) or give a replacement value with `yield`.
    /// Lowered to `match f(x) [ ok(v): v  err(error): [ ... ] ]`.
    fn ask(&mut self) -> PResult<Expr> {
        let start = self.bump().span;
        let value = self.unary()?;
        if !self.at(Tk::Else) {
            let end = self.prev_span().end;
            return Err(Diagnostic::error("V0102", "`ask` needs `else [ ... ]` to handle the failure")
                .at(self.file, Span { start: end, end }, "add `else [ ... ]` here")
                .help("`ask` needs a handler: `ask f() else [ return 0 ]`; use `try f()` to pass the error on"));
        }
        let else_span = self.bump().span;
        let first = self.pos;
        let handler = self.block()?;
        // `error` is bound only when the handler uses it, so an unused failure is not a warning.
        let uses_error = self.tokens[first..self.pos].iter().any(|t| t.kind == Tk::Ident && self.text(*t) == "error");
        let span = start.to(handler.span);
        let v = Ident { name: "__ask_value".into(), span: value.span };
        let ok_arm = MatchArm {
            patterns: vec![Pattern {
                kind: PatternKind::Variant(
                    vec![Ident { name: "ok".into(), span: value.span }],
                    vec![Pattern { kind: PatternKind::Name(vec![v.clone()]), span: value.span }],
                ),
                span: value.span,
            }],
            guard: None,
            body: ArmBody::Expr(Expr { kind: ExprKind::Ident(v.name), span: value.span }),
            span: value.span,
        };
        let binding = if uses_error { PatternKind::Name(vec![Ident { name: "error".into(), span: else_span }]) } else { PatternKind::Wildcard };
        let err_arm = MatchArm {
            patterns: vec![Pattern {
                kind: PatternKind::Variant(vec![Ident { name: "err".into(), span: else_span }], vec![Pattern { kind: binding, span: else_span }]),
                span: else_span,
            }],
            guard: None,
            body: ArmBody::Block(handler),
            span: else_span,
        };
        Ok(Expr { kind: ExprKind::Match(Box::new(value), vec![ok_arm, err_arm]), span })
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let mut e = self.primary()?;
        loop {
            let t = self.tok();
            match t.kind {
                Tk::Dot => {
                    // A leading `.` on the next line continues a method chain.
                    if t.nl_before() && self.peek_at(1) != Tk::Ident && !self.peek_at(1).is_keyword() {
                        break;
                    }
                    self.bump();
                    let name = self.name_or_keyword("field or method name")?;
                    let span = e.span.to(name.span);
                    e = Expr { kind: ExprKind::Field(Box::new(e), name), span };
                }
                Tk::LParen if !t.nl_before() || self.ignore_nl() => {
                    self.bump();
                    let mut args = Vec::new();
                    self.with_nl(true, |p| {
                        while !p.at(Tk::RParen) {
                            let name = if p.at(Tk::Ident) && p.peek_at(1) == Tk::Colon {
                                let n = p.ident("argument name")?;
                                p.bump();
                                Some(n)
                            } else {
                                None
                            };
                            let value = p.expr()?;
                            args.push(Arg { name, value });
                            if !p.eat(Tk::Comma) {
                                break;
                            }
                        }
                        Ok(())
                    })?;
                    let close = self.expect(Tk::RParen, "`)` to close the argument list")?;
                    let span = e.span.to(close.span);
                    e = Expr { kind: ExprKind::Call(Box::new(e), args), span };
                }
                Tk::LBracket if t.joined() => {
                    self.bump();
                    let mut args = Vec::new();
                    self.with_nl(true, |p| {
                        while !p.at(Tk::RBracket) {
                            args.push(p.index_arg()?);
                            if !p.eat(Tk::Comma) {
                                break;
                            }
                        }
                        Ok(())
                    })?;
                    let close = self.expect(Tk::RBracket, "`]` to close the index")?;
                    let span = e.span.to(close.span);
                    e = Expr { kind: ExprKind::Index(Box::new(e), args), span };
                }
                Tk::Question if t.joined() && matches!(self.peek_at(1), Tk::RBracket | Tk::Comma) => {
                    self.bump();
                    let span = e.span.to(t.span);
                    e = Expr { kind: ExprKind::OptionalType(Box::new(e)), span };
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn index_arg(&mut self) -> PResult<Expr> {
        if self.at(Tk::Func) {
            let ty = self.ty()?;
            let span = ty.span;
            return Ok(Expr { kind: ExprKind::TypeExpr(ty), span });
        }
        self.expr()
    }

    fn primary(&mut self) -> PResult<Expr> {
        let t = self.tok();
        let span = t.span;
        let kind = match t.kind {
            Tk::Int => {
                self.bump();
                let text = self.text(t).replace('_', "");
                let value = if let Some(hex) = text.strip_prefix("0x") {
                    u128::from_str_radix(hex, 16)
                } else if let Some(bin) = text.strip_prefix("0b") {
                    u128::from_str_radix(bin, 2)
                } else if let Some(oct) = text.strip_prefix("0o") {
                    u128::from_str_radix(oct, 8)
                } else {
                    text.parse::<u128>()
                };
                match value {
                    Ok(v) if v <= u64::MAX as u128 => ExprKind::Int(v),
                    _ => {
                        return Err(Diagnostic::error("V0105", "integer literal is too large").at(self.file, span, "does not fit in 64 bits"));
                    }
                }
            }
            Tk::Float => {
                self.bump();
                let text = self.text(t).replace('_', "");
                ExprKind::Float(text.parse().unwrap_or(0.0))
            }
            Tk::Str => {
                self.bump();
                ExprKind::Str(self.string_value(t))
            }
            Tk::Char => {
                self.bump();
                let text = self.text(t);
                let value = unescape(&text[1..text.len() - 1]);
                ExprKind::Char(value.chars().next().map_or(0, |c| c as u32))
            }
            Tk::True => {
                self.bump();
                ExprKind::Bool(true)
            }
            Tk::False => {
                self.bump();
                ExprKind::Bool(false)
            }
            Tk::None => {
                self.bump();
                ExprKind::None
            }
            Tk::Null => {
                self.bump();
                ExprKind::Null
            }
            Tk::SelfKw => {
                self.bump();
                ExprKind::SelfValue
            }
            Tk::Ident => {
                self.bump();
                ExprKind::Ident(self.text(t).to_string())
            }
            Tk::LParen => {
                self.bump();
                let e = self.with_nl(true, |p| p.expr())?;
                let close = self.expect(Tk::RParen, "`)`")?;
                return Ok(Expr { kind: e.kind, span: span.to(close.span) });
            }
            Tk::LBracket => {
                self.bump();
                let mut items = Vec::new();
                let mut repeat = None;
                self.with_nl(true, |p| {
                    while !p.at(Tk::RBracket) {
                        items.push(p.expr()?);
                        if items.len() == 1 && p.eat(Tk::Semi) {
                            repeat = Some(p.expr()?);
                            break;
                        }
                        if !p.eat(Tk::Comma) {
                            break;
                        }
                    }
                    Ok(())
                })?;
                let close = self.expect(Tk::RBracket, "`]` to close the array literal")?;
                let span = span.to(close.span);
                if let Some(count) = repeat {
                    let value = items.pop().unwrap();
                    return Ok(Expr { kind: ExprKind::ArrayRepeat(Box::new(value), Box::new(count)), span });
                }
                return Ok(Expr { kind: ExprKind::Array(items), span });
            }
            Tk::Match => {
                self.bump();
                let scrutinee = self.expr()?;
                return self.match_rest(span, scrutinee);
            }
            Tk::Init | Tk::Test | Tk::Type => {
                // Contextual keywords used as names in expressions (`Type.init(...)` is handled by Field).
                self.bump();
                ExprKind::Ident(self.text(t).to_string())
            }
            _ => {
                let mut d = self.expected("an expression");
                if t.kind == Tk::LBracket {
                    d = d.help("blocks start with `[` after a space; indexing needs `[` directly after the value");
                }
                return Err(d);
            }
        };
        Ok(Expr { kind, span })
    }

    fn match_rest(&mut self, start: Span, scrutinee: Expr) -> PResult<Expr> {
        if !self.at(Tk::LBracket) {
            return Err(self.expected("`[` to start the match arms"));
        }
        let open = self.bump();
        let mut arms = Vec::new();
        self.with_nl(false, |p| {
            loop {
                while p.eat(Tk::Comma) || p.eat(Tk::Semi) {}
                if p.at(Tk::RBracket) || p.at(Tk::Eof) {
                    break;
                }
                let arm_start = p.tok().span;
                let mut patterns = vec![p.pattern()?];
                while p.eat(Tk::Pipe) {
                    patterns.push(p.pattern()?);
                }
                let guard = if p.eat(Tk::When) { Some(p.with_nl(true, |p| p.expr())?) } else { None };
                p.expect(Tk::Colon, "`:` after the pattern")?;
                let body = if p.at(Tk::LBracket) && !p.tok().joined() { ArmBody::Block(p.block()?) } else { ArmBody::Expr(p.expr()?) };
                arms.push(MatchArm { patterns, guard, body, span: arm_start.to(p.prev_span()) });
                if !p.at_stmt_end() && !p.at(Tk::Comma) {
                    return Err(p.expected("a line break or `,` between match arms"));
                }
            }
            Ok(())
        })?;
        if !self.at(Tk::RBracket) {
            return Err(Diagnostic::error("V0104", "unclosed match").at(self.file, open.span, "this `[` is never closed"));
        }
        let close = self.bump();
        Ok(Expr { kind: ExprKind::Match(Box::new(scrutinee), arms), span: start.to(close.span) })
    }

    fn pattern(&mut self) -> PResult<Pattern> {
        self.enter()?;
        let r = self.pattern_inner();
        self.leave();
        r
    }

    fn pattern_inner(&mut self) -> PResult<Pattern> {
        let start = self.tok().span;
        let kind = match self.peek() {
            Tk::Else => {
                self.bump();
                PatternKind::Wildcard
            }
            Tk::Ident if self.text(self.tok()) == "_" => {
                self.bump();
                PatternKind::Wildcard
            }
            Tk::None => {
                let t = self.bump();
                PatternKind::Name(vec![Ident { name: "none".into(), span: t.span }])
            }
            Tk::Ident => {
                let path = self.dotted_path("pattern")?;
                if self.at(Tk::LParen) && self.tok().joined() {
                    self.bump();
                    let mut subs = Vec::new();
                    self.with_nl(true, |p| {
                        while !p.at(Tk::RParen) {
                            subs.push(p.pattern()?);
                            if !p.eat(Tk::Comma) {
                                break;
                            }
                        }
                        Ok(())
                    })?;
                    self.expect(Tk::RParen, "`)`")?;
                    PatternKind::Variant(path, subs)
                } else {
                    PatternKind::Name(path)
                }
            }
            Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::True | Tk::False | Tk::Minus => {
                let lo = self.literal_pattern_expr()?;
                if matches!(self.peek(), Tk::DotDot | Tk::DotDotEq) {
                    let inclusive = self.bump().kind == Tk::DotDotEq;
                    let hi = self.literal_pattern_expr()?;
                    PatternKind::Range { lo: Box::new(lo), hi: Box::new(hi), inclusive }
                } else {
                    PatternKind::Literal(Box::new(lo))
                }
            }
            _ => return Err(self.expected("a pattern")),
        };
        Ok(Pattern { kind, span: start.to(self.prev_span()) })
    }

    fn literal_pattern_expr(&mut self) -> PResult<Expr> {
        let start = self.tok().span;
        if self.eat(Tk::Minus) {
            let inner = self.primary()?;
            let span = start.to(inner.span);
            return Ok(Expr { kind: ExprKind::Unary(UnOp::Neg, Box::new(inner)), span });
        }
        match self.peek() {
            Tk::Int | Tk::Float | Tk::Str | Tk::Char | Tk::True | Tk::False => self.primary(),
            _ => Err(self.expected("a literal")),
        }
    }
}

fn is_item_start(kind: Tk) -> bool {
    matches!(
        kind,
        Tk::Func
            | Tk::Type
            | Tk::Enum
            | Tk::Interface
            | Tk::Impl
            | Tk::Alias
            | Tk::Const
            | Tk::Var
            | Tk::Use
            | Tk::Using
            | Tk::Public
            | Tk::Private
            | Tk::Internal
            | Tk::Extern
            | Tk::Export
            | Tk::Compile
            | Tk::Test
            | Tk::DocComment
    )
}

fn is_binary_operator(kind: Tk) -> bool {
    binary_op(kind).is_some()
}

/// Operator, precedence and right-associativity. Higher binds tighter.
fn binary_op(kind: Tk) -> Option<(BinOp, u8, bool)> {
    Some(match kind {
        Tk::QuestionQuestion => (BinOp::Coalesce, 1, true),
        Tk::OrOr => (BinOp::Or, 2, false),
        Tk::AndAnd => (BinOp::And, 3, false),
        Tk::EqEq => (BinOp::Eq, 4, false),
        Tk::NotEq => (BinOp::Ne, 4, false),
        Tk::Lt => (BinOp::Lt, 4, false),
        Tk::Le => (BinOp::Le, 4, false),
        Tk::Gt => (BinOp::Gt, 4, false),
        Tk::Ge => (BinOp::Ge, 4, false),
        Tk::Pipe => (BinOp::BitOr, 5, false),
        Tk::Caret => (BinOp::BitXor, 6, false),
        Tk::Amp => (BinOp::BitAnd, 7, false),
        Tk::Shl => (BinOp::Shl, 8, false),
        Tk::Shr => (BinOp::Shr, 8, false),
        Tk::Plus => (BinOp::Add, 9, false),
        Tk::Minus => (BinOp::Sub, 9, false),
        Tk::PlusWrap => (BinOp::AddWrap, 9, false),
        Tk::MinusWrap => (BinOp::SubWrap, 9, false),
        Tk::Star => (BinOp::Mul, 10, false),
        Tk::Slash => (BinOp::Div, 10, false),
        Tk::Percent => (BinOp::Rem, 10, false),
        Tk::StarWrap => (BinOp::MulWrap, 10, false),
        _ => return None,
    })
}
