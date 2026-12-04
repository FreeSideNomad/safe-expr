//! A name-keyed host for tests, tools and low-volume use.
//! It is built purely on the public registration API ([`Namespace`]), like any other host.
use crate::namespace::{IndexReader, MethodCall, Namespace, Reader};
use crate::{Arity, Environment, Error, Value, err};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

type Method = Arc<dyn Fn(&[Value]) -> Result<Value, Error> + Send + Sync>;

/// A context that stores values by dotted path (`account.current`), with its own [`Environment`].
///
/// Convenient for tests, tools and configuration checks; production hosts usually register
/// namespaces over their own types instead.
#[derive(Default)]
pub struct MapContext {
    names: HashMap<String, usize>,
    values: Vec<Value>,
    indexed_names: HashMap<String, usize>,
    indexed: Vec<BTreeMap<NaiveDate, Decimal>>,
    methods: HashMap<(String, String), (Arity, Method)>,
}

impl MapContext {
    /// An empty context.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set (or update) the value at a dotted path, e.g. `account.current`.
    pub fn set(&mut self, path: &str, v: impl Into<Value>) {
        match self.names.get(path) {
            Some(i) => self.values[*i] = v.into(),
            None => {
                self.names.insert(path.into(), self.values.len());
                self.values.push(v.into());
            }
        }
    }

    /// A value-dated series: `path[d]` yields the latest value on or before `d`.
    pub fn set_indexed<I: IntoIterator<Item = (NaiveDate, Decimal)>>(&mut self, path: &str, v: I) {
        let series = v.into_iter().collect();
        match self.indexed_names.get(path) {
            Some(i) => self.indexed[*i] = series,
            None => {
                self.indexed_names.insert(path.into(), self.indexed.len());
                self.indexed.push(series);
            }
        }
    }

    /// A method callable as `path.name(args)`.
    pub fn set_method<F>(&mut self, path: &str, name: &str, arity: Arity, f: F)
    where
        F: Fn(&[Value]) -> Result<Value, Error> + Send + Sync + 'static,
    {
        self.methods
            .insert((path.into(), name.into()), (arity, Arc::new(f)));
    }

    /// An environment (standard functions) exposing every name set so far.
    /// Values may change afterwards; new names need a new environment.
    pub fn environment(&self) -> Environment<MapContext> {
        let mut env = Environment::new();
        let roots: BTreeSet<&str> = self
            .names
            .keys()
            .chain(self.indexed_names.keys())
            .chain(self.methods.keys().map(|(p, _)| p))
            .map(|p| p.split('.').next().unwrap())
            .collect();
        let shared = Arc::new(Names {
            names: self.names.clone(),
            indexed: self.indexed_names.clone(),
            methods: self.methods.clone(),
        });
        for root in roots {
            env.namespace(MapNamespace {
                root: root.into(),
                names: shared.clone(),
            });
        }
        env
    }
}

struct Names {
    names: HashMap<String, usize>,
    indexed: HashMap<String, usize>,
    methods: HashMap<(String, String), (Arity, Method)>,
}

struct MapNamespace {
    root: String,
    names: Arc<Names>,
}

impl MapNamespace {
    fn full(&self, rest: &[&str]) -> String {
        std::iter::once(self.root.as_str())
            .chain(rest.iter().copied())
            .collect::<Vec<_>>()
            .join(".")
    }
}

impl Namespace<MapContext> for MapNamespace {
    fn root(&self) -> &str {
        &self.root
    }
    fn field(&self, rest: &[&str]) -> Option<Reader<MapContext>> {
        let i = *self.names.names.get(&self.full(rest))?;
        Some(Arc::new(move |c: &MapContext| Ok(c.values[i].clone())))
    }
    fn indexed(&self, rest: &[&str]) -> Option<IndexReader<MapContext>> {
        let i = *self.names.indexed.get(&self.full(rest))?;
        Some(Arc::new(move |c: &MapContext, key: &Value| {
            let d = key.as_date()?;
            match c.indexed[i].range(..=d).next_back() {
                Some((_, v)) => Ok(Value::Num(*v)),
                None => err(format!("no value on or before {d}")),
            }
        }))
    }
    fn method(&self, rest: &[&str], name: &str) -> Option<(Arity, MethodCall<MapContext>)> {
        let (arity, f) = self
            .names
            .methods
            .get(&(self.full(rest), name.to_string()))?
            .clone();
        Some((
            arity,
            Arc::new(move |_: &MapContext, args: &[Value]| f(args)),
        ))
    }
}
