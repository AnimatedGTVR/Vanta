use std::collections::HashSet;
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::ast::{
    BinaryOperator, Expression, LogicalOperator, Program, Statement, Type, UnaryOperator,
};
use crate::diagnostic::Diagnostic;

pub(crate) fn build(program: &Program, input: &Path, output: &Path) -> Result<(), Diagnostic> {
    let source = lower(program)?;
    if fs::canonicalize(output)
        .is_ok_and(|path| fs::canonicalize(input).is_ok_and(|input| path == input))
    {
        return Err(error("the native output path names the Vanta source file"));
    }
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = BuildDir::create(parent).map_err(|cause| {
        error(format!(
            "could not stage the executable in `{}`: {cause}",
            parent.display()
        ))
    })?;
    let source_file = temp.0.join("program.rs");
    let executable = temp
        .0
        .join(format!("program{}", std::env::consts::EXE_SUFFIX));
    fs::write(&source_file, source)
        .map_err(|cause| error(format!("could not write generated Rust: {cause}")))?;
    let result = Command::new("rustc")
        .args([
            "--edition=2024",
            "-O",
            "-C",
            "lto=fat",
            "-C",
            "codegen-units=1",
            "-C",
            "target-cpu=native",
            "-C",
            "panic=abort",
        ])
        .arg(&source_file)
        .arg("-o")
        .arg(&executable)
        .output()
        .map_err(|cause| error(format!("could not launch rustc: {cause}")))?;
    if !result.status.success() {
        return Err(error(format!(
            "native compilation failed\n{}",
            String::from_utf8_lossy(&result.stderr).trim_end()
        )));
    }
    fs::rename(&executable, output)
        .map_err(|cause| error(format!("could not install `{}`: {cause}", output.display())))
}

struct BuildDir(PathBuf);

impl BuildDir {
    fn create(parent: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let directory = parent.join(format!(".vanta-build-{}-{sequence}", process::id()));
            match fs::create_dir(&directory) {
                Ok(()) => return Ok(Self(directory)),
                Err(cause) if cause.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(cause) => return Err(cause),
            }
        }
    }
}

impl Drop for BuildDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn lower(program: &Program) -> Result<String, Diagnostic> {
    if !program.uses.is_empty() || !program.packs.is_empty() || !program.globals.is_empty() {
        return Err(error(
            "native builds currently accept a single module containing functions",
        ));
    }
    let mut functions = HashSet::new();
    for function in &program.functions {
        if !functions.insert(function.name.as_str()) {
            return Err(error(format!("duplicate function `{}`", function.name)));
        }
    }
    let entry = program
        .functions
        .iter()
        .find(|function| function.name == "Start")
        .ok_or_else(|| error("entry function `Start` was not found"))?;
    if !entry.parameters.is_empty() {
        return Err(error("entry function `Start` must take no arguments"));
    }

    let mut output = String::from(include_str!("native_runtime.inc"));
    output.push_str("\nfn main() { v_fn_Start(0); }\n");
    for function in &program.functions {
        let mut generator = Generator {
            output: &mut output,
            functions: &functions,
            scopes: vec![HashSet::new()],
        };
        write!(generator.output, "fn v_fn_{}(v_depth: u16", function.name).unwrap();
        for parameter in &function.parameters {
            generator.define(&parameter.name)?;
            let mutable = if parameter.mutable { "mut " } else { "" };
            write!(
                generator.output,
                ", {mutable}v_var_{}: {}",
                parameter.name,
                rust_type(&parameter.ty)?
            )
            .unwrap();
        }
        writeln!(
            generator.output,
            ") -> {} {{",
            rust_type(&function.return_type)?
        )
        .unwrap();
        generator
            .output
            .push_str("if v_depth >= 256 { v_fail(\"maximum call depth of 256 exceeded\"); }\n");
        generator.statements(&function.body)?;
        generator.output.push_str("}\n");
    }
    Ok(output)
}

struct Generator<'a> {
    output: &'a mut String,
    functions: &'a HashSet<&'a str>,
    scopes: Vec<HashSet<String>>,
}

impl Generator<'_> {
    fn define(&mut self, name: &str) -> Result<(), Diagnostic> {
        if self.scopes.iter().any(|scope| scope.contains(name)) {
            return Err(error(format!("`{name}` is already defined")));
        }
        self.scopes.last_mut().unwrap().insert(name.to_owned());
        Ok(())
    }

    fn read(&self, name: &str) -> Result<String, Diagnostic> {
        if !self.scopes.iter().any(|scope| scope.contains(name)) {
            return Err(error(format!("unknown variable `{name}`")));
        }
        Ok(format!("v_var_{name}"))
    }

    fn block(&mut self, body: &[Statement]) -> Result<(), Diagnostic> {
        self.output.push_str(" {\n");
        self.scopes.push(HashSet::new());
        self.statements(body)?;
        self.scopes.pop();
        self.output.push_str("}\n");
        Ok(())
    }

    fn statements(&mut self, statements: &[Statement]) -> Result<(), Diagnostic> {
        for statement in statements {
            match statement {
                Statement::Bind {
                    name,
                    mutable,
                    ty,
                    value,
                } => {
                    let value = self.expression(value)?;
                    self.define(name)?;
                    let mutable = if *mutable { "mut " } else { "" };
                    let annotation = ty
                        .as_ref()
                        .map(rust_type)
                        .transpose()?
                        .map_or(String::new(), |name| format!(": {name}"));
                    writeln!(
                        self.output,
                        "let {mutable}v_var_{name}{annotation} = {value};"
                    )
                    .unwrap();
                }
                Statement::Assign { name, value } => {
                    let value = self.expression(value)?;
                    let name = self.read(name)?;
                    writeln!(self.output, "{name} = {value};").unwrap();
                }
                Statement::Return(value) => {
                    let value = value
                        .as_ref()
                        .map(|value| self.expression(value))
                        .transpose()?
                        .unwrap_or_else(|| "()".into());
                    writeln!(self.output, "return {value};").unwrap();
                }
                Statement::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    let condition = self.expression(condition)?;
                    write!(self.output, "if {condition}").unwrap();
                    self.block(then_body)?;
                    if !else_body.is_empty() {
                        self.output.push_str("else");
                        self.block(else_body)?;
                    }
                }
                Statement::While { condition, body } => {
                    let condition = self.expression(condition)?;
                    write!(self.output, "while {condition}").unwrap();
                    self.block(body)?;
                }
                Statement::Loop { body } => {
                    self.output.push_str("loop");
                    self.block(body)?;
                }
                Statement::Break => self.output.push_str("break;\n"),
                Statement::Skip => self.output.push_str("continue;\n"),
                Statement::Expression(value) => {
                    let value = self.expression(value)?;
                    writeln!(self.output, "{value};").unwrap();
                }
                Statement::For { .. } => {
                    return Err(error("`for` is not supported in native builds yet"));
                }
                Statement::Ask { .. } => {
                    return Err(error("`ask` is not supported in native builds yet"));
                }
            }
        }
        Ok(())
    }

    fn expression(&self, expression: &Expression) -> Result<String, Diagnostic> {
        Ok(match expression {
            Expression::Integer(value) => format!("{value}_i64"),
            Expression::Bool(value) => value.to_string(),
            Expression::String(text) => self.string(text)?,
            Expression::RawString(text) => format!("String::from({text:?})"),
            Expression::Variable(name) => format!("{}.clone()", self.read(name)?),
            Expression::Unary { operator, operand } => {
                let operand = self.expression(operand)?;
                match operator {
                    UnaryOperator::Negate => format!("v_neg({operand})"),
                    UnaryOperator::Not => format!("v_not({operand})"),
                }
            }
            Expression::Binary {
                left,
                operator,
                right,
            } => {
                let left = self.expression(left)?;
                let right = self.expression(right)?;
                let operation = match operator {
                    BinaryOperator::Add => "v_add",
                    BinaryOperator::Subtract => "v_sub",
                    BinaryOperator::Multiply => "v_mul",
                    BinaryOperator::Divide => "v_div",
                    BinaryOperator::Remainder => "v_rem",
                    BinaryOperator::Equal => "v_eq",
                    BinaryOperator::NotEqual => "v_ne",
                    BinaryOperator::Less => "v_lt",
                    BinaryOperator::LessEqual => "v_le",
                    BinaryOperator::Greater => "v_gt",
                    BinaryOperator::GreaterEqual => "v_ge",
                };
                format!("{operation}({left}, {right})")
            }
            Expression::Logical {
                left,
                operator,
                right,
            } => {
                let left = self.expression(left)?;
                let right = self.expression(right)?;
                let operator = match operator {
                    LogicalOperator::And => "&&",
                    LogicalOperator::Or => "||",
                };
                format!("({left} {operator} {right})")
            }
            Expression::Index { target, index } => {
                let vector = match target.as_ref() {
                    Expression::Variable(name) => self.read(name)?,
                    expression => self.expression(expression)?,
                };
                format!("v_index(&({vector}), {})", self.expression(index)?)
            }
            Expression::Call { name, arguments } => self.call(name, arguments)?,
            Expression::Float(_) => {
                return Err(error("floats are not supported in native builds yet"));
            }
            Expression::List(_) => {
                return Err(error(
                    "list literals are not supported in native builds yet",
                ));
            }
            Expression::Pack { .. } => {
                return Err(error("packs are not supported in native builds yet"));
            }
        })
    }

    fn call(&self, name: &str, arguments: &[Expression]) -> Result<String, Diagnostic> {
        let mut values = arguments
            .iter()
            .map(|value| self.expression(value))
            .collect::<Result<Vec<_>, _>>()?;
        let function = match name {
            "emit" => "v_emit".into(),
            "emitError" => "v_emit_error".into(),
            "Env.Args" => "v_args".into(),
            "String.ToInt" => "v_to_int".into(),
            "Process.Exit" => "v_exit".into(),
            _ if self.functions.contains(name) => {
                values.insert(0, "v_depth + 1".into());
                format!("v_fn_{name}")
            }
            _ => {
                return Err(error(format!(
                    "call to `{name}` is unavailable in native builds"
                )));
            }
        };
        Ok(format!("{function}({})", values.join(", ")))
    }

    fn string(&self, text: &str) -> Result<String, Diagnostic> {
        if !text.contains('{') {
            return Ok(format!("String::from({text:?})"));
        }
        let mut code =
            String::from("{ let mut v_text = String::new(); use std::fmt::Write as _;\n");
        let mut rest = text;
        while let Some((literal, tail)) = rest.split_once('{') {
            let (name, next) = tail
                .split_once('}')
                .ok_or_else(|| error("unclosed interpolation in string"))?;
            let variable = self.read(name)?;
            writeln!(code, "v_text.push_str({literal:?}); write!(v_text, \"{{}}\", VDisplay(&{variable})).unwrap();").unwrap();
            rest = next;
        }
        writeln!(code, "v_text.push_str({rest:?}); v_text }}").unwrap();
        Ok(code)
    }
}

fn rust_type(ty: &Type) -> Result<&'static str, Diagnostic> {
    match ty {
        Type::Int => Ok("i64"),
        Type::Bool => Ok("bool"),
        Type::String => Ok("String"),
        Type::List(element) if **element == Type::String => Ok("Vec<String>"),
        Type::Void => Ok("()"),
        _ => Err(error(format!(
            "type `{ty:?}` is unavailable in native builds"
        ))),
    }
}

fn error(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(message, 0, 0)
}
