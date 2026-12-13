//! Environment (registrations), compiler and evaluator.
use crate::functions::FnDef;
use crate::namespace::{IndexReader, MethodCall, Namespace, Reader, Variable};
use crate::parse::{self, Ast, BinOp, UnOp};
use crate::value::add_period;
use crate::{Arity, Error, Functions, Value, err};
use rust_decimal::prelude::*;
use smallvec::SmallVec;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, RwLock};

// ---- environment -------------------------------------------------------------------

/// Everything expressions may refer to, for host context type `C`.
pub struct Environment<C> {
    functions: Functions,
    namespaces: Vec<Arc<dyn Namespace<C>>>,
}

impl<C> Clone for Environment<C> {
    fn clone(&self) -> Self {
        Environment {
            functions: self.functions.clone(),
            namespaces: self.namespaces.clone(),
        }
    }
}

impl<C: 'static> Default for Environment<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C: 'static> Environment<C> {
    /// Standard math/date functions, no namespaces.
    pub fn new() -> Self {
        Environment {
            functions: Functions::standard(),
            namespaces: Vec::new(),
        }
    }

    /// No functions, no namespaces.
    pub fn empty() -> Self {
        Environment {
            functions: Functions::empty(),
            namespaces: Vec::new(),
        }
    }

    /// Register (or replace) a function.
    pub fn function<F>(&mut self, name: &str, arity: Arity, f: F) -> &mut Self
    where
        F: Fn(&[Value]) -> Result<Value, Error> + Send + Sync + 'static,
    {
        self.functions.register(name, arity, f);
        self
    }

    /// The function set, e.g. to register several functions at once.
    pub fn functions_mut(&mut self) -> &mut Functions {
        &mut self.functions
    }

    /// Register a namespace. A later registration with the same root replaces an earlier one.
    pub fn namespace<N: Namespace<C> + 'static>(&mut self, ns: N) -> &mut Self {
        self.namespaces.push(Arc::new(ns));
        self
    }

    /// Register a top-level variable.
    pub fn variable<F>(&mut self, name: &str, f: F) -> &mut Self
    where
        F: Fn(&C) -> Result<Value, Error> + Send + Sync + 'static,
    {
        self.namespace(Variable {
            name: name.into(),
            reader: Arc::new(f),
        })
    }

    fn find(&self, root: &str) -> Option<&Arc<dyn Namespace<C>>> {
        self.namespaces.iter().rev().find(|n| n.root() == root)
    }

    /// Whether a namespace or top-level variable is currently registered under `root`.
    pub fn has_namespace(&self, root: &str) -> bool {
        self.find(root).is_some()
    }

    /// Parse and resolve every name; the result is ready to evaluate many times.
    pub fn compile(&self, src: &str) -> Result<Program<C>, Error> {
        let ast = parse::parse(src)?;
        let mut c = Compiler {
            env: self,
            tables: Tables::default(),
            seen: HashMap::new(),
        };
        let root = c.node(&ast)?;
        Ok(Program {
            source: src.into(),
            root,
            tables: c.tables,
        })
    }
}

// ---- compiled form ------------------------------------------------------------------

#[derive(Clone)]
enum Node {
    Lit(Value),
    Load(u32),
    Index(u32, Box<Node>),
    Method(u32, Box<[Node]>),
    Call(Arc<FnDef>, Box<[Node]>),
    Neg(Box<Node>),
    Not(Box<Node>),
    Bin(BinOp, Box<Node>, Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Cond(Box<Node>, Box<Node>, Box<Node>),
}

struct Tables<C> {
    readers: Vec<Reader<C>>,
    indexers: Vec<IndexReader<C>>,
    methods: Vec<MethodCall<C>>,
}

impl<C> Default for Tables<C> {
    fn default() -> Self {
        Tables {
            readers: Vec::new(),
            indexers: Vec::new(),
            methods: Vec::new(),
        }
    }
}

/// A compiled expression for host context `C`. Self-contained: it owns its resolved slots.
pub struct Program<C> {
    source: Arc<str>,
    root: Node,
    tables: Tables<C>,
}

impl<C> fmt::Debug for Program<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Program({:?})", self.source)
    }
}

impl<C> Program<C> {
    /// The source text this program was compiled from.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The constant value if this program evaluates to a single literal (after constant folding).
    pub fn as_constant(&self) -> Option<&Value> {
        match &self.root {
            Node::Lit(v) => Some(v),
            _ => None,
        }
    }

    /// Evaluate against a context. Programs are immutable and may be shared across threads.
    #[inline]
    pub fn eval(&self, ctx: &C) -> Result<Value, Error> {
        eval(&self.root, &self.tables, ctx)
    }
}

/// Compiled-program cache keyed by source text (one per environment), optionally bounded.
pub struct ProgramCache<C> {
    map: RwLock<HashMap<Arc<str>, Arc<Program<C>>>>,
    capacity: Option<usize>,
}

impl<C> Default for ProgramCache<C> {
    fn default() -> Self {
        ProgramCache {
            map: RwLock::new(HashMap::new()),
            capacity: None,
        }
    }
}

impl<C: 'static> ProgramCache<C> {
    /// An empty unbounded cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty cache bounded to `capacity` entries (`0` disables caching and compiles uncached).
    ///
    /// When the cache reaches `capacity`, the next miss clears all entries before inserting.
    pub fn with_capacity(capacity: usize) -> Self {
        ProgramCache {
            map: RwLock::new(HashMap::new()),
            capacity: Some(capacity),
        }
    }

    /// Maximum entry limit, or `None` when unbounded.
    pub fn capacity(&self) -> Option<usize> {
        self.capacity
    }

    /// Remove every cached program.
    pub fn clear(&self) {
        self.map.write().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// The compiled program for `src`, compiling it against `env` the first time.
    /// Compile errors are returned and not cached.
    pub fn get_or_compile(
        &self,
        src: &str,
        env: &Environment<C>,
    ) -> Result<Arc<Program<C>>, Error> {
        if self.capacity == Some(0) {
            return Ok(Arc::new(env.compile(src)?));
        }
        if let Some(p) = self.map.read().unwrap_or_else(|e| e.into_inner()).get(src) {
            return Ok(p.clone());
        }
        let p = Arc::new(env.compile(src)?);
        let mut w = self.map.write().unwrap_or_else(|e| e.into_inner());
        if Some(w.len()) == self.capacity && !w.contains_key(src) {
            w.clear();
        }
        Ok(w.entry(p.source.clone()).or_insert(p).clone())
    }

    /// The number of cached programs.
    pub fn len(&self) -> usize {
        self.map.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Whether the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

// ---- compiler ------------------------------------------------------------------------

struct Compiler<'a, C> {
    env: &'a Environment<C>,
    tables: Tables<C>,
    /// dedupe slots by (kind, path) within one program
    seen: HashMap<(u8, String), u32>,
}

/// Flatten `a.b.c` into ["a", "b", "c"]; None if the expression is not a pure path.
fn path_of(ast: &Ast) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut cur = ast;
    loop {
        match cur {
            Ast::Ident(s) => {
                parts.push(s.as_str());
                break;
            }
            Ast::Member(base, name) => {
                parts.push(name.as_str());
                cur = base;
            }
            _ => return None,
        }
    }
    parts.reverse();
    Some(parts)
}

impl<C: 'static> Compiler<'_, C> {
    fn slot<T>(
        &mut self,
        kind: u8,
        key: String,
        make: impl FnOnce(&Environment<C>) -> Option<T>,
        push: fn(&mut Tables<C>, T) -> u32,
    ) -> Option<u32> {
        if let Some(id) = self.seen.get(&(kind, key.clone())) {
            return Some(*id);
        }
        let item = make(self.env)?;
        let id = push(&mut self.tables, item);
        self.seen.insert((kind, key), id);
        Some(id)
    }

    fn load(&mut self, path: &[&str]) -> Option<u32> {
        self.slot(
            0,
            path.join("."),
            |env| env.find(path[0])?.field(&path[1..]),
            |t, r| {
                t.readers.push(r);
                (t.readers.len() - 1) as u32
            },
        )
    }

    fn indexer(&mut self, path: &[&str]) -> Option<u32> {
        self.slot(
            1,
            path.join("."),
            |env| env.find(path[0])?.indexed(&path[1..]),
            |t, r| {
                t.indexers.push(r);
                (t.indexers.len() - 1) as u32
            },
        )
    }

    fn node(&mut self, ast: &Ast) -> Result<Node, Error> {
        Ok(match ast {
            Ast::Num(n) => Node::Lit(Value::Num(*n)),
            Ast::Bool(b) => Node::Lit(Value::Bool(*b)),
            Ast::Str(s) => Node::Lit(Value::Str(s.as_str().into())),
            Ast::Ident(_) | Ast::Member(..) => {
                let path =
                    path_of(ast).ok_or_else(|| Error("member access on a non-object".into()))?;
                match self.load(&path) {
                    Some(id) => Node::Load(id),
                    None if self.indexer(&path).is_some() => {
                        let p = path.join(".");
                        return err(format!("'{p}' must be indexed, e.g. {p}[value_date]"));
                    }
                    None => return err(format!("unknown variable '{}'", path.join("."))),
                }
            }
            Ast::Index(base, key) => {
                let path = path_of(base)
                    .ok_or_else(|| Error("only named values can be indexed".into()))?;
                match self.indexer(&path) {
                    Some(id) => Node::Index(id, Box::new(self.node(key)?)),
                    None if self.load(&path).is_some() => {
                        return err(format!("'{}' cannot be indexed", path.join(".")));
                    }
                    None => return err(format!("unknown variable '{}'", path.join("."))),
                }
            }
            Ast::Call(callee, args) => {
                let args: Box<[Node]> = args
                    .iter()
                    .map(|a| self.node(a))
                    .collect::<Result<_, _>>()?;
                match callee.as_ref() {
                    Ast::Ident(name) => {
                        let f = self
                            .env
                            .functions
                            .get(name)
                            .ok_or_else(|| Error(format!("unknown function '{name}'")))?;
                        if !f.arity.accepts(args.len()) {
                            return err(format!(
                                "function '{name}' does not accept {} argument(s)",
                                args.len()
                            ));
                        }
                        fold(Node::Call(f.clone(), args))
                    }
                    Ast::Member(obj, method) => {
                        let path = path_of(obj)
                            .ok_or_else(|| Error(format!("cannot call '{method}' here")))?;
                        let full = format!("{}.{method}", path.join("."));
                        let ns = self
                            .env
                            .find(path[0])
                            .ok_or_else(|| Error(format!("unknown method '{full}'")))?;
                        let (arity, call) = ns
                            .method(&path[1..], method)
                            .ok_or_else(|| Error(format!("unknown method '{full}'")))?;
                        if !arity.accepts(args.len()) {
                            return err(format!(
                                "method '{full}' does not accept {} argument(s)",
                                args.len()
                            ));
                        }
                        self.tables.methods.push(call);
                        Node::Method((self.tables.methods.len() - 1) as u32, args)
                    }
                    _ => return err("only functions and methods can be called"),
                }
            }
            Ast::Unary(UnOp::Neg, e) => fold(Node::Neg(Box::new(self.node(e)?))),
            Ast::Unary(UnOp::Not, e) => fold(Node::Not(Box::new(self.node(e)?))),
            Ast::Binary(BinOp::And, l, r) => {
                Node::And(Box::new(self.node(l)?), Box::new(self.node(r)?))
            }
            Ast::Binary(BinOp::Or, l, r) => {
                Node::Or(Box::new(self.node(l)?), Box::new(self.node(r)?))
            }
            Ast::Binary(op, l, r) => fold(Node::Bin(
                *op,
                Box::new(self.node(l)?),
                Box::new(self.node(r)?),
            )),
            Ast::Cond(c, t, e) => Node::Cond(
                Box::new(self.node(c)?),
                Box::new(self.node(t)?),
                Box::new(self.node(e)?),
            ),
        })
    }
}

/// Constant-fold a node whose inputs are all literals (and whose function is pure).
/// Errors are left for run time so they surface where the user expects them.
fn fold(n: Node) -> Node {
    let lit = |n: &Node| match n {
        Node::Lit(v) => Some(v.clone()),
        _ => None,
    };
    let folded = match &n {
        Node::Call(f, args) if f.pure => args
            .iter()
            .map(lit)
            .collect::<Option<Vec<_>>>()
            .and_then(|a| (f.f)(&a).ok()),
        Node::Neg(e) => lit(e).and_then(|v| negate(v).ok()),
        Node::Not(e) => lit(e)
            .and_then(|v| v.as_bool().ok())
            .map(|b| Value::Bool(!b)),
        Node::Bin(op, l, r) => match (lit(l), lit(r)) {
            (Some(a), Some(b)) => binary(*op, a, b).ok(),
            _ => None,
        },
        _ => None,
    };
    folded.map(Node::Lit).unwrap_or(n)
}

// ---- evaluator --------------------------------------------------------------------------

type Args = SmallVec<[Value; 4]>;

fn eval_args<C>(args: &[Node], t: &Tables<C>, c: &C) -> Result<Args, Error> {
    let mut out = Args::new();
    for a in args {
        out.push(eval(a, t, c)?);
    }
    Ok(out)
}

fn eval<C>(n: &Node, t: &Tables<C>, c: &C) -> Result<Value, Error> {
    match n {
        Node::Lit(v) => Ok(v.clone()),
        Node::Load(id) => (t.readers[*id as usize])(c),
        Node::Index(id, key) => (t.indexers[*id as usize])(c, &eval(key, t, c)?),
        Node::Method(id, args) => (t.methods[*id as usize])(c, &eval_args(args, t, c)?),
        Node::Call(f, args) => (f.f)(&eval_args(args, t, c)?),
        Node::Neg(e) => negate(eval(e, t, c)?),
        Node::Not(e) => Ok(Value::Bool(!eval(e, t, c)?.as_bool()?)),
        Node::And(l, r) => Ok(Value::Bool(
            eval(l, t, c)?.as_bool()? && eval(r, t, c)?.as_bool()?,
        )),
        Node::Or(l, r) => Ok(Value::Bool(
            eval(l, t, c)?.as_bool()? || eval(r, t, c)?.as_bool()?,
        )),
        Node::Cond(k, a, b) => {
            if eval(k, t, c)?.as_bool()? {
                eval(a, t, c)
            } else {
                eval(b, t, c)
            }
        }
        Node::Bin(op, l, r) => binary(*op, eval(l, t, c)?, eval(r, t, c)?),
    }
}

fn negate(v: Value) -> Result<Value, Error> {
    match v {
        Value::Num(x) => Ok(Value::Num(-x)),
        Value::Period { months, days } => Ok(Value::Period {
            months: months.checked_neg().ok_or_else(period_range)?,
            days: days.checked_neg().ok_or_else(period_range)?,
        }),
        v => err(format!("cannot negate {}", v.type_name())),
    }
}

fn period_range() -> Error {
    Error("period out of range".into())
}

fn overflow<T>() -> Result<T, Error> {
    err("arithmetic overflow")
}

fn pow(x: Decimal, y: Decimal) -> Result<Decimal, Error> {
    if y.fract() == Decimal::ZERO {
        if let Some(e) = y.to_i64() {
            return x.checked_powi(e).map_or_else(overflow, Ok);
        }
    }
    x.checked_powd(y).map_or_else(overflow, Ok)
}

pub(crate) fn binary(op: BinOp, l: Value, r: Value) -> Result<Value, Error> {
    use BinOp::*;
    use Value::*;
    Ok(match (op, &l, &r) {
        (Add, Num(a), Num(b)) => Num(a.checked_add(*b).map_or_else(overflow, Ok)?),
        (Sub, Num(a), Num(b)) => Num(a.checked_sub(*b).map_or_else(overflow, Ok)?),
        (Mul, Num(a), Num(b)) => Num(a.checked_mul(*b).map_or_else(overflow, Ok)?),
        (Div, Num(_), Num(b)) if b.is_zero() => return err("division by zero"),
        (Div, Num(a), Num(b)) => Num(a.checked_div(*b).map_or_else(overflow, Ok)?),
        (Rem, Num(_), Num(b)) if b.is_zero() => return err("division by zero"),
        (Rem, Num(a), Num(b)) => Num(a.checked_rem(*b).map_or_else(overflow, Ok)?),
        (Pow, Num(a), Num(b)) => Num(pow(*a, *b)?),

        (Add, Date(d), Period { months, days }) | (Add, Period { months, days }, Date(d)) => {
            return add_period(*d, *months, *days);
        }
        (Sub, Date(d), Period { months, days }) => {
            let (m, n) = (months.checked_neg(), days.checked_neg());
            return add_period(*d, m.ok_or_else(period_range)?, n.ok_or_else(period_range)?);
        }
        (Sub, Date(a), Date(b)) => Num(crate::value::days_between(*b, *a)?),
        (
            Add,
            Period {
                months: m1,
                days: d1,
            },
            Period {
                months: m2,
                days: d2,
            },
        ) => Period {
            months: m1.checked_add(*m2).ok_or_else(period_range)?,
            days: d1.checked_add(*d2).ok_or_else(period_range)?,
        },

        (Eq, _, _) => Bool(l == r),
        (Ne, _, _) => Bool(l != r),
        (Lt | Le | Gt | Ge, _, _) => {
            let ord = match (&l, &r) {
                (Num(a), Num(b)) => a.cmp(b),
                (Date(a), Date(b)) => a.cmp(b),
                (Str(a), Str(b)) => a.cmp(b),
                _ => {
                    return err(format!(
                        "cannot compare {} with {}",
                        l.type_name(),
                        r.type_name()
                    ));
                }
            };
            Bool(match op {
                Lt => ord.is_lt(),
                Le => ord.is_le(),
                Gt => ord.is_gt(),
                _ => ord.is_ge(),
            })
        }
        _ => {
            return err(format!(
                "cannot apply '{}' to {} and {}",
                op.symbol(),
                l.type_name(),
                r.type_name()
            ));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MapContext;

    #[test]
    fn program_cache_recovers_from_poison_on_read_write_len_and_clear() {
        let env = Environment::<MapContext>::new();
        let cache = ProgramCache::with_capacity(4);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = cache.map.write().unwrap();
            panic!("poison cache");
        }));
        assert!(cache.map.is_poisoned());
        let p = cache.get_or_compile("1 + 2", &env).unwrap();
        assert!(Arc::ptr_eq(
            &p,
            &cache.get_or_compile("1 + 2", &env).unwrap()
        ));
        assert_eq!(cache.len(), 1);
        cache.clear();
        assert_eq!(cache.len(), 0);
    }
}
