use crate::ast::*;
use crate::diagnostic::Diagnostic;
use crate::token::{Token, TokenKind};

pub fn parse(tokens: Vec<Token>) -> Result<Program, Diagnostic> {
    Parser {
        tokens,
        current: 0,
        loop_depth: 0,
    }
    .program()
}

struct Parser {
    tokens: Vec<Token>,
    current: usize,
    loop_depth: usize,
}

impl Parser {
    fn program(&mut self) -> Result<Program, Diagnostic> {
        self.expect_simple(TokenKind::Module, "expected `module`")?;
        let module = self.dotted_name("expected module name")?;
        self.end_directive("expected a newline or `;` after the module declaration")?;
        let mut uses = Vec::new();
        while self.take_simple(TokenKind::Use) {
            uses.push(self.dotted_name("expected module name after `@use`")?);
            self.end_directive("expected a newline or `;` after `@use`")?;
        }
        let mut globals = Vec::new();
        let mut packs = Vec::new();
        let mut functions = Vec::new();
        while !self.check(&TokenKind::Eof) {
            if self.check(&TokenKind::Use) {
                return Err(self.error("`@use` must come before any function"));
            }
            if self.take_simple(TokenKind::Let) {
                let global = self.global()?;
                if globals
                    .iter()
                    .any(|existing: &Global| existing.name == global.name)
                {
                    return Err(self.error(format!("duplicate module binding `{}`", global.name)));
                }
                globals.push(global);
            } else if self.check(&TokenKind::Mut) {
                return Err(self.error("module-level bindings must use `let`, not `mut`"));
            } else if self.take_simple(TokenKind::Pack) {
                let pack = self.pack()?;
                if packs
                    .iter()
                    .any(|existing: &Pack| existing.name == pack.name)
                {
                    return Err(self.error(format!("duplicate pack `{}`", pack.name)));
                }
                packs.push(pack);
            } else {
                functions.push(self.function()?);
            }
        }
        Ok(Program {
            module,
            uses,
            globals,
            packs,
            functions,
        })
    }

    /// Parses an immutable module-level configuration value.
    fn global(&mut self) -> Result<Global, Diagnostic> {
        let name = self.identifier("expected module binding name")?;
        let ty = if self.take_simple(TokenKind::ColonColon) {
            Some(self.ty()?)
        } else {
            None
        };
        self.expect_simple(TokenKind::Equal, "expected `=` in module binding")?;
        let value = self.expression()?;
        if !constant_expression(&value) {
            return Err(self.error("module binding initializers cannot call functions"));
        }
        self.expect_simple(TokenKind::Semicolon, "expected `;` after module binding")?;
        Ok(Global { name, ty, value })
    }

    /// Parses one product-type declaration after its `pack` keyword.
    fn pack(&mut self) -> Result<Pack, Diagnostic> {
        let name = self.identifier("expected pack name")?;
        if !name.chars().next().is_some_and(char::is_uppercase) {
            return Err(self.error("pack names must begin with an uppercase letter"));
        }
        self.expect_simple(TokenKind::LeftBrace, "expected `{` after pack name")?;
        let mut fields = Vec::new();
        while !self.check(&TokenKind::RightBrace) {
            let field = self.identifier("expected field name")?;
            self.expect_simple(TokenKind::ColonColon, "expected `::` before field type")?;
            let ty = self.ty()?;
            self.expect_simple(TokenKind::Semicolon, "expected `;` after pack field")?;
            if fields
                .iter()
                .any(|existing: &PackField| existing.name == field)
            {
                return Err(self.error(format!("duplicate field `{field}` in pack `{name}`")));
            }
            fields.push(PackField { name: field, ty });
        }
        self.advance();
        Ok(Pack { name, fields })
    }

    fn dotted_name(&mut self, message: &str) -> Result<String, Diagnostic> {
        let mut name = self.identifier(message)?;
        while self.take_simple(TokenKind::Dot) {
            name.push('.');
            name.push_str(&self.identifier("expected name after `.`")?);
        }
        Ok(name)
    }

    fn function(&mut self) -> Result<Function, Diagnostic> {
        let public = self.take_simple(TokenKind::Pub);
        if matches!(self.peek().kind, TokenKind::Identifier(_))
            && self.peek_n(1).is_some_and(|token| {
                matches!(token.kind, TokenKind::LeftBracket | TokenKind::LeftParen)
            })
        {
            return self.expression_function(public);
        }
        self.expect_simple(TokenKind::Func, "expected `func`")?;
        let name = self.identifier("expected function name")?;
        self.expect_simple(TokenKind::LeftParen, "expected `(`")?;
        let mut parameters = Vec::new();
        if !self.check(&TokenKind::RightParen) {
            loop {
                let mutable = if self.take_simple(TokenKind::Mut) {
                    true
                } else {
                    self.expect_simple(TokenKind::Let, "parameters begin with `let` or `mut`")?;
                    false
                };
                parameters.push(self.parameter(mutable, TokenKind::ColonColon)?);
                if !self.take_simple(TokenKind::Comma) {
                    break;
                }
            }
        }
        self.expect_simple(TokenKind::RightParen, "expected `)`")?;
        self.expect_simple(TokenKind::ColonColon, "expected `::` before return type")?;
        let return_type = self.ty()?;
        let body = self.block()?;
        Ok(Function {
            name,
            public,
            parameters,
            return_type,
            body,
        })
    }

    fn parameter(&mut self, mutable: bool, separator: TokenKind) -> Result<Parameter, Diagnostic> {
        let name = self.identifier("expected parameter name")?;
        let message = if separator == TokenKind::Colon {
            "expected `:` before parameter type"
        } else {
            "expected `::` before parameter type"
        };
        self.expect_simple(separator, message)?;
        let ty = self.ty()?;
        Ok(Parameter { name, mutable, ty })
    }

    fn expression_function(&mut self, public: bool) -> Result<Function, Diagnostic> {
        let name = self.identifier("expected function name")?;
        let bracketed = self.take_simple(TokenKind::LeftBracket);
        let (close, separator, close_message) = if bracketed {
            (
                TokenKind::RightBracket,
                TokenKind::ColonColon,
                "expected `]` after the parameters",
            )
        } else {
            self.expect_simple(TokenKind::LeftParen, "expected `(` after the name")?;
            (
                TokenKind::RightParen,
                TokenKind::Colon,
                "expected `)` after the parameters",
            )
        };
        let mut parameters = Vec::new();
        while !self.check(&close) {
            let parameter = self.parameter(false, separator.clone())?;
            if parameters
                .iter()
                .any(|existing: &Parameter| existing.name == parameter.name)
            {
                return Err(self.error(format!("duplicate parameter `{}`", parameter.name)));
            }
            parameters.push(parameter);
            if !self.take_simple(TokenKind::Comma) {
                break;
            }
        }
        self.expect_simple(close, close_message)?;
        self.expect_simple(TokenKind::Arrow, "expected `->` before the result type")?;
        let return_type = self.ty()?;
        let body = if bracketed {
            self.pipe_clauses(&name)?
        } else if self.take_simple(TokenKind::Equal) {
            vec![Statement::Return(Some(self.expression()?))]
        } else {
            self.when_clauses(&name)?
        };
        Ok(Function {
            name,
            public,
            parameters,
            return_type,
            body,
        })
    }

    fn when_clauses(&mut self, name: &str) -> Result<Vec<Statement>, Diagnostic> {
        if !self.at_when() {
            return Err(self.error("expected `=` or `when` after the result type"));
        }
        let mut body = Vec::new();
        while self.at_when() {
            self.advance();
            body.push(self.guarded_clause(TokenKind::Colon, "expected `:` after the guard")?);
        }
        if !self.take_simple(TokenKind::Else) {
            return Err(self.error(format!(
                "rule function `{name}` needs a final `else` fallback"
            )));
        }
        self.expect_simple(TokenKind::Colon, "expected `:` after `else`")?;
        body.push(Statement::Return(Some(self.expression()?)));
        if self.check(&TokenKind::Else) {
            return Err(self.error("the fallback clause must be last"));
        }
        Ok(body)
    }

    fn at_when(&self) -> bool {
        matches!(&self.peek().kind, TokenKind::Identifier(word) if word == "when")
    }

    fn pipe_clauses(&mut self, name: &str) -> Result<Vec<Statement>, Diagnostic> {
        let mut body = Vec::new();
        while self.take_simple(TokenKind::Pipe) {
            if self.take_simple(TokenKind::FatArrow) {
                body.push(Statement::Return(Some(self.expression()?)));
                if self.check(&TokenKind::Pipe) {
                    return Err(self.error("the fallback clause must be last"));
                }
                return Ok(body);
            }
            body.push(
                self.guarded_clause(TokenKind::FatArrow, "expected `=>` after the clause guard")?,
            );
        }
        Err(self.error(format!(
            "rule function `{name}` needs a final `| =>` fallback"
        )))
    }

    fn guarded_clause(
        &mut self,
        separator: TokenKind,
        message: &str,
    ) -> Result<Statement, Diagnostic> {
        let condition = self.expression()?;
        self.expect_simple(separator, message)?;
        let result = self.expression()?;
        Ok(Statement::If {
            condition,
            then_body: vec![Statement::Return(Some(result))],
            else_body: Vec::new(),
        })
    }

    fn block(&mut self) -> Result<Vec<Statement>, Diagnostic> {
        self.expect_simple(TokenKind::LeftBrace, "expected `{`")?;
        let mut statements = Vec::new();
        while !self.check(&TokenKind::RightBrace) {
            if self.check(&TokenKind::Eof) {
                return Err(self.error("expected `}`"));
            }
            statements.push(self.statement()?);
        }
        self.advance();
        Ok(statements)
    }

    fn statement(&mut self) -> Result<Statement, Diagnostic> {
        if self.take_simple(TokenKind::Let) {
            return self.binding(false);
        }
        if self.take_simple(TokenKind::Mut) {
            return self.binding(true);
        }
        if self.take_simple(TokenKind::Return) {
            let value = if self.check(&TokenKind::Semicolon) {
                None
            } else {
                Some(self.expression()?)
            };
            self.expect_simple(TokenKind::Semicolon, "expected `;` after return")?;
            return Ok(Statement::Return(value));
        }
        if self.take_simple(TokenKind::For) {
            let name = self.identifier("expected loop variable after `for`")?;
            self.expect_simple(TokenKind::In, "expected `in` after loop variable")?;
            let first = self.expression()?;
            let iterable = if self.take_simple(TokenKind::DotDot) {
                let end = self.expression()?;
                let step = if self.take_simple(TokenKind::By) {
                    Some(self.expression()?)
                } else {
                    None
                };
                Iterable::Range {
                    start: first,
                    end,
                    step,
                }
            } else {
                Iterable::List(first)
            };
            self.loop_depth += 1;
            let body = self.block()?;
            self.loop_depth -= 1;
            return Ok(Statement::For {
                name,
                iterable,
                body,
            });
        }
        if self.take_simple(TokenKind::While) {
            let condition = self.expression()?;
            self.loop_depth += 1;
            let body = self.block()?;
            self.loop_depth -= 1;
            return Ok(Statement::While { condition, body });
        }
        if self.take_simple(TokenKind::Loop) {
            self.loop_depth += 1;
            let body = self.block()?;
            self.loop_depth -= 1;
            return Ok(Statement::Loop { body });
        }
        if self.take_simple(TokenKind::Break) {
            if self.loop_depth == 0 {
                return Err(self.error("`break` may only be used inside a loop"));
            }
            self.expect_simple(TokenKind::Semicolon, "expected `;` after `break`")?;
            return Ok(Statement::Break);
        }
        if self.take_simple(TokenKind::Skip) {
            if self.loop_depth == 0 {
                return Err(self.error("`skip` may only be used inside a loop"));
            }
            self.expect_simple(TokenKind::Semicolon, "expected `;` after `skip`")?;
            return Ok(Statement::Skip);
        }
        if self.take_simple(TokenKind::Ask) {
            let (value, else_body) = self.ask_tail()?;
            return Ok(Statement::Ask {
                binding: None,
                value,
                else_body,
            });
        }
        if self.take_simple(TokenKind::If) {
            return self.if_statement();
        }
        match self.peek().kind.clone() {
            TokenKind::Identifier(name)
                if self
                    .peek_n(1)
                    .is_some_and(|t| matches!(t.kind, TokenKind::Equal)) =>
            {
                self.advance();
                self.advance();
                let value = self.expression()?;
                self.expect_simple(TokenKind::Semicolon, "expected `;` after assignment")?;
                return Ok(Statement::Assign { name, value });
            }
            _ => {}
        }
        let expression = self.expression()?;
        self.expect_simple(TokenKind::Semicolon, "expected `;` after expression")?;
        Ok(Statement::Expression(expression))
    }

    fn if_statement(&mut self) -> Result<Statement, Diagnostic> {
        let condition = self.expression()?;
        let then_body = self.block()?;
        let else_body = if self.take_simple(TokenKind::Else) {
            if self.take_simple(TokenKind::If) {
                vec![self.if_statement()?]
            } else {
                self.block()?
            }
        } else {
            Vec::new()
        };
        Ok(Statement::If {
            condition,
            then_body,
            else_body,
        })
    }

    fn binding(&mut self, mutable: bool) -> Result<Statement, Diagnostic> {
        let name = self.identifier("expected variable name")?;
        let ty = if self.take_simple(TokenKind::ColonColon) {
            Some(self.ty()?)
        } else {
            None
        };
        self.expect_simple(TokenKind::Equal, "expected `=` in binding")?;
        if self.take_simple(TokenKind::Ask) {
            let (value, else_body) = self.ask_tail()?;
            return Ok(Statement::Ask {
                binding: Some(AskBinding { name, mutable, ty }),
                value,
                else_body,
            });
        }
        let value = self.expression()?;
        self.expect_simple(TokenKind::Semicolon, "expected `;` after binding")?;
        Ok(Statement::Bind {
            name,
            mutable,
            ty,
            value,
        })
    }

    /// `Expr else { ... };` after `ask`
    fn ask_tail(&mut self) -> Result<(Expression, Vec<Statement>), Diagnostic> {
        let value = self.expression()?;
        self.expect_simple(TokenKind::Else, "expected `else` after `ask` expression")?;
        let else_body = self.block()?;
        self.expect_simple(
            TokenKind::Semicolon,
            "expected `;` after `ask ... else { }`",
        )?;
        Ok((value, else_body))
    }

    fn expression(&mut self) -> Result<Expression, Diagnostic> {
        self.or()
    }
    fn or(&mut self) -> Result<Expression, Diagnostic> {
        let mut expr = self.and()?;
        while self.take_simple(TokenKind::PipePipe) {
            expr = Expression::Logical {
                left: Box::new(expr),
                operator: LogicalOperator::Or,
                right: Box::new(self.and()?),
            };
        }
        Ok(expr)
    }
    fn and(&mut self) -> Result<Expression, Diagnostic> {
        let mut expr = self.equality()?;
        while self.take_simple(TokenKind::AmpAmp) {
            expr = Expression::Logical {
                left: Box::new(expr),
                operator: LogicalOperator::And,
                right: Box::new(self.equality()?),
            };
        }
        Ok(expr)
    }
    fn equality(&mut self) -> Result<Expression, Diagnostic> {
        let mut expr = self.comparison()?;
        while let Some(op) = self.take_binary(&[
            (TokenKind::EqualEqual, BinaryOperator::Equal),
            (TokenKind::BangEqual, BinaryOperator::NotEqual),
        ]) {
            expr = Expression::Binary {
                left: Box::new(expr),
                operator: op,
                right: Box::new(self.comparison()?),
            };
        }
        Ok(expr)
    }
    fn comparison(&mut self) -> Result<Expression, Diagnostic> {
        let mut expr = self.term()?;
        while let Some(op) = self.take_binary(&[
            (TokenKind::Less, BinaryOperator::Less),
            (TokenKind::LessEqual, BinaryOperator::LessEqual),
            (TokenKind::Greater, BinaryOperator::Greater),
            (TokenKind::GreaterEqual, BinaryOperator::GreaterEqual),
        ]) {
            expr = Expression::Binary {
                left: Box::new(expr),
                operator: op,
                right: Box::new(self.term()?),
            };
        }
        Ok(expr)
    }
    fn term(&mut self) -> Result<Expression, Diagnostic> {
        let mut expr = self.factor()?;
        while let Some(op) = self.take_binary(&[
            (TokenKind::Plus, BinaryOperator::Add),
            (TokenKind::Minus, BinaryOperator::Subtract),
        ]) {
            expr = Expression::Binary {
                left: Box::new(expr),
                operator: op,
                right: Box::new(self.factor()?),
            };
        }
        Ok(expr)
    }
    fn factor(&mut self) -> Result<Expression, Diagnostic> {
        let mut expr = self.unary()?;
        while let Some(op) = self.take_binary(&[
            (TokenKind::Star, BinaryOperator::Multiply),
            (TokenKind::Slash, BinaryOperator::Divide),
            (TokenKind::Percent, BinaryOperator::Remainder),
        ]) {
            expr = Expression::Binary {
                left: Box::new(expr),
                operator: op,
                right: Box::new(self.unary()?),
            };
        }
        Ok(expr)
    }
    fn unary(&mut self) -> Result<Expression, Diagnostic> {
        if self.take_simple(TokenKind::Minus) {
            return Ok(Expression::Unary {
                operator: UnaryOperator::Negate,
                operand: Box::new(self.unary()?),
            });
        }
        if self.take_simple(TokenKind::Bang) {
            return Ok(Expression::Unary {
                operator: UnaryOperator::Not,
                operand: Box::new(self.unary()?),
            });
        }
        self.call()
    }
    fn call(&mut self) -> Result<Expression, Diagnostic> {
        let mut expr = self.primary()?;
        loop {
            if self.take_simple(TokenKind::LeftBracket) {
                let index = self.expression()?;
                self.expect_simple(TokenKind::RightBracket, "expected `]` after index")?;
                expr = Expression::Index {
                    target: Box::new(expr),
                    index: Box::new(index),
                };
                continue;
            }
            if !self.take_simple(TokenKind::LeftParen) {
                break;
            }
            let name = match expr {
                Expression::Variable(name) => name,
                _ => return Err(self.error("only named functions can be called")),
            };
            let mut arguments = Vec::new();
            if !self.check(&TokenKind::RightParen) {
                loop {
                    arguments.push(self.expression()?);
                    if !self.take_simple(TokenKind::Comma) {
                        break;
                    }
                }
            }
            self.expect_simple(TokenKind::RightParen, "expected `)` after arguments")?;
            expr = Expression::Call { name, arguments };
        }
        Ok(expr)
    }
    fn primary(&mut self) -> Result<Expression, Diagnostic> {
        let token = self.advance().clone();
        match token.kind {
            TokenKind::Integer(value) => Ok(Expression::Integer(value)),
            TokenKind::Float(value) => Ok(Expression::Float(value)),
            TokenKind::String(value) => Ok(Expression::String(value)),
            TokenKind::RawString(value) => Ok(Expression::RawString(value)),
            TokenKind::True => Ok(Expression::Bool(true)),
            TokenKind::False => Ok(Expression::Bool(false)),
            TokenKind::Identifier(mut name) => {
                while self.take_simple(TokenKind::Dot) {
                    name.push('.');
                    name.push_str(&self.identifier("expected name after `.`")?);
                }
                if name.chars().next().is_some_and(char::is_uppercase)
                    && self.take_simple(TokenKind::LeftBrace)
                {
                    let mut fields = Vec::new();
                    while !self.check(&TokenKind::RightBrace) {
                        let field = self.identifier("expected field name")?;
                        self.expect_simple(TokenKind::Equal, "expected `=` after field name")?;
                        let value = self.expression()?;
                        if fields.iter().any(|(existing, _)| existing == &field) {
                            return Err(self.error(format!("duplicate field `{field}`")));
                        }
                        fields.push((field, value));
                        if !self.take_simple(TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect_simple(TokenKind::RightBrace, "expected `}` after pack value")?;
                    Ok(Expression::Pack { name, fields })
                } else {
                    Ok(Expression::Variable(name))
                }
            }
            TokenKind::LeftBracket => {
                let mut items = Vec::new();
                if !self.check(&TokenKind::RightBracket) {
                    loop {
                        items.push(self.expression()?);
                        if !self.take_simple(TokenKind::Comma) {
                            break;
                        }
                    }
                }
                self.expect_simple(TokenKind::RightBracket, "expected `]` after list items")?;
                Ok(Expression::List(items))
            }
            TokenKind::LeftParen => {
                let expr = self.expression()?;
                self.expect_simple(TokenKind::RightParen, "expected `)`")?;
                Ok(expr)
            }
            _ => Err(Diagnostic::new(
                "expected expression",
                token.line,
                token.column,
            )),
        }
    }

    fn ty(&mut self) -> Result<Type, Diagnostic> {
        let token = self.advance().clone();
        match token.kind {
            TokenKind::Identifier(name) => match name.as_str() {
                "int" => Ok(Type::Int),
                "float" => Ok(Type::Float),
                "bool" => Ok(Type::Bool),
                "string" => Ok(Type::String),
                "void" => Ok(Type::Void),
                "json" => Ok(Type::Json),
                "list" => {
                    self.expect_simple(TokenKind::Less, "expected `<` after `list`")?;
                    let element = self.ty()?;
                    self.expect_simple(TokenKind::Greater, "expected `>` after list element type")?;
                    Ok(Type::List(Box::new(element)))
                }
                "map" => {
                    self.expect_simple(TokenKind::Less, "expected `<` after `map`")?;
                    let value = self.ty()?;
                    self.expect_simple(TokenKind::Greater, "expected `>` after map value type")?;
                    Ok(Type::Map(Box::new(value)))
                }
                _ => Ok(Type::Named(name)),
            },
            _ => Err(Diagnostic::new("expected type", token.line, token.column)),
        }
    }
    fn take_binary(&mut self, choices: &[(TokenKind, BinaryOperator)]) -> Option<BinaryOperator> {
        for (kind, op) in choices {
            if self.check(kind) {
                self.advance();
                return Some(*op);
            }
        }
        None
    }
    fn identifier(&mut self, message: &str) -> Result<String, Diagnostic> {
        let token = self.advance().clone();
        if let TokenKind::Identifier(name) = token.kind {
            Ok(name)
        } else {
            Err(Diagnostic::new(message, token.line, token.column))
        }
    }
    fn expect_simple(&mut self, kind: TokenKind, message: &str) -> Result<(), Diagnostic> {
        if self.take_simple(kind) {
            Ok(())
        } else {
            Err(self.error(message))
        }
    }
    fn take_simple(&mut self, kind: TokenKind) -> bool {
        if self.check(&kind) {
            self.advance();
            true
        } else {
            false
        }
    }
    fn check(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(&self.peek().kind) == std::mem::discriminant(kind)
    }
    fn advance(&mut self) -> &Token {
        let index = self.current;
        if !self.check(&TokenKind::Eof) {
            self.current += 1;
        }
        &self.tokens[index]
    }
    fn peek(&self) -> &Token {
        &self.tokens[self.current]
    }
    fn peek_n(&self, n: usize) -> Option<&Token> {
        self.tokens.get(self.current + n)
    }
    fn end_directive(&mut self, message: &str) -> Result<(), Diagnostic> {
        if self.take_simple(TokenKind::Semicolon)
            || self.check(&TokenKind::Eof)
            || self.peek().line > self.tokens[self.current - 1].line
        {
            Ok(())
        } else {
            Err(self.error(message))
        }
    }
    fn error(&self, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(message, self.peek().line, self.peek().column)
    }
}

fn constant_expression(expression: &Expression) -> bool {
    match expression {
        Expression::Integer(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::String(_)
        | Expression::RawString(_)
        | Expression::Variable(_) => true,
        Expression::List(items) => items.iter().all(constant_expression),
        Expression::Pack { fields, .. } => {
            fields.iter().all(|(_, value)| constant_expression(value))
        }
        Expression::Unary { operand, .. } => constant_expression(operand),
        Expression::Binary { left, right, .. } | Expression::Logical { left, right, .. } => {
            constant_expression(left) && constant_expression(right)
        }
        Expression::Index { target, index } => {
            constant_expression(target) && constant_expression(index)
        }
        Expression::Call { .. } => false,
    }
}
