//! Namespaces: how a host exposes objects (fields, indexers, methods) to expressions.
use crate::{Arity, Error, Value, err};
use std::collections::HashMap;
use std::sync::Arc;

/// Reads a value from the host context. Resolved once at compile time, called at evaluation.
pub type Reader<C> = Arc<dyn Fn(&C) -> Result<Value, Error> + Send + Sync>;
/// Reads `path[key]` from the host context.
pub type IndexReader<C> = Arc<dyn Fn(&C, &Value) -> Result<Value, Error> + Send + Sync>;
/// Calls `path.method(args)` against the host context.
pub type MethodCall<C> = Arc<dyn Fn(&C, &[Value]) -> Result<Value, Error> + Send + Sync>;

/// A root name in expressions (`account`, `calendar`, `value_date`, ...) and what hangs off it.
///
/// `rest` is the dotted path after the root: for `account.principal` the root is `account` and
/// `rest` is `["principal"]`; for a bare variable like `value_date`, `rest` is empty.
/// Return `None` for anything the namespace does not provide: the compiler reports it.
pub trait Namespace<C>: Send + Sync {
    /// The root name this namespace answers for.
    fn root(&self) -> &str;
    /// A reader for `root.rest...` used as a value.
    fn field(&self, _rest: &[&str]) -> Option<Reader<C>> {
        None
    }
    /// A reader for `root.rest...[key]`.
    fn indexed(&self, _rest: &[&str]) -> Option<IndexReader<C>> {
        None
    }
    /// The arity and implementation of `root.rest....name(args)`.
    fn method(&self, _rest: &[&str], _name: &str) -> Option<(Arity, MethodCall<C>)> {
        None
    }
}

/// A single top-level variable.
pub(crate) struct Variable<C> {
    pub name: String,
    pub reader: Reader<C>,
}

impl<C> Namespace<C> for Variable<C> {
    fn root(&self) -> &str {
        &self.name
    }
    fn field(&self, rest: &[&str]) -> Option<Reader<C>> {
        rest.is_empty().then(|| self.reader.clone())
    }
}

// ---- methods on host objects ------------------------------------------------------

/// The signature of a method on host objects of type `T`.
pub type MethodFn<T> = dyn Fn(&T, &[Value]) -> Result<Value, Error> + Send + Sync;

/// Named methods callable on host objects of type `T`.
pub struct MethodRegistry<T> {
    methods: Vec<(String, Arity, Arc<MethodFn<T>>)>,
}

impl<T> Default for MethodRegistry<T> {
    fn default() -> Self {
        Self {
            methods: Vec::new(),
        }
    }
}

impl<T> Clone for MethodRegistry<T> {
    fn clone(&self) -> Self {
        Self {
            methods: self.methods.clone(),
        }
    }
}

impl<T> MethodRegistry<T> {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register (or replace) a method.
    pub fn register<F>(&mut self, name: &str, arity: Arity, f: F) -> &mut Self
    where
        F: Fn(&T, &[Value]) -> Result<Value, Error> + Send + Sync + 'static,
    {
        self.methods.retain(|(n, _, _)| n != name);
        self.methods.push((name.to_string(), arity, Arc::new(f)));
        self
    }

    /// The arity and implementation of the method `name`, if registered.
    pub fn get(&self, name: &str) -> Option<(Arity, Arc<MethodFn<T>>)> {
        self.methods
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, a, f)| (*a, f.clone()))
    }
}

// ---- generic object namespace -------------------------------------------------------

type FieldFn<T> = dyn Fn(&T) -> Result<Value, Error> + Send + Sync;
type Lookup<C, T> = dyn Fn(&C) -> Option<&T> + Send + Sync;

enum Source<C, T> {
    /// One object for everyone, captured at registration (reference data, calendars, ...).
    Shared(Arc<T>),
    /// Found in the context at evaluation time (per-account objects, ...).
    Context(Arc<Lookup<C, T>>),
}

impl<C, T> Clone for Source<C, T> {
    fn clone(&self) -> Self {
        match self {
            Source::Shared(t) => Source::Shared(t.clone()),
            Source::Context(f) => Source::Context(f.clone()),
        }
    }
}

/// Exposes an object of type `T` under a root name, with registered fields and methods:
/// `calendar.name`, `calendar.is_business_day(d)`.
pub struct ObjectNamespace<C, T> {
    root: String,
    source: Source<C, T>,
    fields: HashMap<String, Arc<FieldFn<T>>>,
    methods: MethodRegistry<T>,
}

impl<C: 'static, T: Send + Sync + 'static> ObjectNamespace<C, T> {
    /// One object for every evaluation (reference data, calendars, ...), captured now.
    pub fn shared(root: &str, object: Arc<T>) -> Self {
        Self::with_source(root, Source::Shared(object))
    }

    /// The object is looked up in the context on every access; `None` is reported as an error.
    pub fn from_context<F>(root: &str, lookup: F) -> Self
    where
        F: Fn(&C) -> Option<&T> + Send + Sync + 'static,
    {
        Self::with_source(root, Source::Context(Arc::new(lookup)))
    }

    fn with_source(root: &str, source: Source<C, T>) -> Self {
        ObjectNamespace {
            root: root.into(),
            source,
            fields: HashMap::new(),
            methods: MethodRegistry::new(),
        }
    }

    /// Expose `root.name`.
    pub fn field<F>(mut self, name: &str, f: F) -> Self
    where
        F: Fn(&T) -> Result<Value, Error> + Send + Sync + 'static,
    {
        self.fields.insert(name.into(), Arc::new(f));
        self
    }

    /// Expose `root.name(args)`.
    pub fn method<F>(mut self, name: &str, arity: Arity, f: F) -> Self
    where
        F: Fn(&T, &[Value]) -> Result<Value, Error> + Send + Sync + 'static,
    {
        self.methods.register(name, arity, f);
        self
    }

    /// Replace the methods with those of `methods`.
    pub fn methods(mut self, methods: MethodRegistry<T>) -> Self {
        self.methods = methods;
        self
    }

    /// Run `f` against the object, resolving it from the source.
    fn with_object<R>(
        source: &Source<C, T>,
        root: &str,
        c: &C,
        f: impl FnOnce(&T) -> Result<R, Error>,
    ) -> Result<R, Error> {
        match source {
            Source::Shared(t) => f(t),
            Source::Context(lookup) => match lookup(c) {
                Some(t) => f(t),
                None => err(format!("no '{root}' object is available here")),
            },
        }
    }
}

impl<C: 'static, T: Send + Sync + 'static> Namespace<C> for ObjectNamespace<C, T> {
    fn root(&self) -> &str {
        &self.root
    }

    fn field(&self, rest: &[&str]) -> Option<Reader<C>> {
        let [name] = rest else { return None };
        let f = self.fields.get(*name)?.clone();
        let (source, root) = (self.source.clone(), self.root.clone());
        Some(Arc::new(move |c: &C| {
            Self::with_object(&source, &root, c, |t| f(t))
        }))
    }

    fn method(&self, rest: &[&str], name: &str) -> Option<(Arity, MethodCall<C>)> {
        if !rest.is_empty() {
            return None;
        }
        let (arity, f) = self.methods.get(name)?;
        let (source, root) = (self.source.clone(), self.root.clone());
        Some((
            arity,
            Arc::new(move |c: &C, args: &[Value]| {
                Self::with_object(&source, &root, c, |t| f(t, args))
            }),
        ))
    }
}
