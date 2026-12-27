//! Shared plumbing that is not part of the public API.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::pin::Pin;
use std::sync::{self, LazyLock, PoisonError};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;

pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Hashes snowflakes. Their low bits barely vary, so multiply and fold.
#[derive(Default)]
pub(crate) struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }
    fn write_u64(&mut self, n: u64) {
        let product = u128::from(self.0 ^ n) * 0x9E37_79B9_7F4A_7C15;
        self.0 = (product as u64) ^ ((product >> 64) as u64);
    }
}

pub(crate) type IdMap<V> = HashMap<u64, V, BuildHasherDefault<IdHasher>>;

/// `std::sync::RwLock` that ignores poisoning: a panicking handler must not take the cache down.
#[derive(Default)]
pub(crate) struct RwLock<T: ?Sized>(sync::RwLock<T>);

impl<T> RwLock<T> {
    pub(crate) const fn new(value: T) -> Self {
        Self(sync::RwLock::new(value))
    }
    pub(crate) fn read(&self) -> sync::RwLockReadGuard<'_, T> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }
    pub(crate) fn write(&self) -> sync::RwLockWriteGuard<'_, T> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T> std::fmt::Debug for Mutex<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Mutex(..)")
    }
}
impl<T> std::fmt::Debug for RwLock<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RwLock(..)")
    }
}

/// `std::sync::Mutex` that ignores poisoning.
#[derive(Default)]
pub(crate) struct Mutex<T: ?Sized>(sync::Mutex<T>);

impl<T> Mutex<T> {
    pub(crate) const fn new(value: T) -> Self {
        Self(sync::Mutex::new(value))
    }
    pub(crate) fn lock(&self) -> sync::MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Keeps one copy of each unknown enum string that Discord sends. Bounded, because it never frees.
pub(crate) fn intern(value: &str) -> &'static str {
    static TABLE: LazyLock<Mutex<HashSet<&'static str>>> = LazyLock::new(Mutex::default);
    let mut table = TABLE.lock();
    if let Some(found) = table.get(value) {
        return found;
    }
    if table.len() >= 4096 || value.len() > 256 {
        return "unknown";
    }
    let leaked: &'static str = Box::leak(value.to_owned().into_boxed_str());
    table.insert(leaked);
    leaked
}

// Deserialisation helpers. Discord sends IDs as strings, adds fields and enum values without notice
// and sends null where documentation promises a value, so everything here leans towards accepting.

#[derive(Deserialize)]
#[serde(untagged)]
enum Number<'a> {
    U64(u64),
    I64(i64),
    F64(f64),
    #[serde(borrow)]
    Str(std::borrow::Cow<'a, str>),
}

impl Number<'_> {
    fn as_u64(&self) -> Option<u64> {
        match self {
            Number::U64(n) => Some(*n),
            Number::I64(n) => u64::try_from(*n).ok(),
            Number::F64(n) => Some(*n as u64),
            Number::Str(s) => s.parse().ok(),
        }
    }
    fn as_i64(&self) -> Option<i64> {
        match self {
            Number::U64(n) => i64::try_from(*n).ok(),
            Number::I64(n) => Some(*n),
            Number::F64(n) => Some(*n as i64),
            Number::Str(s) => s.parse().ok(),
        }
    }
}

pub(crate) fn lenient_i32<'de, D: Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    let n = Option::<Number<'de>>::deserialize(d)?.and_then(|n| n.as_i64()).unwrap_or(0);
    Ok(i32::try_from(n).unwrap_or(i32::MAX))
}

/// A snowflake (or any integer) sent as a string or a number.
pub(crate) fn id<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    Number::deserialize(d)?.as_u64().ok_or_else(|| serde::de::Error::custom("invalid snowflake"))
}

/// An optional snowflake; pair with `#[serde(default)]`.
pub(crate) fn opt_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    Ok(Option::<Number<'de>>::deserialize(d)?.and_then(|n| n.as_u64()))
}

/// A bit field sent as a string or a number, where null means zero.
pub(crate) fn bits<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    Ok(opt_id(d)?.unwrap_or(0))
}

/// A list of snowflakes, where null means empty.
pub(crate) fn ids<'de, D: Deserializer<'de>, C: FromIterator<u64>>(d: D) -> Result<C, D::Error> {
    let raw = Option::<Vec<Number<'de>>>::deserialize(d)?.unwrap_or_default();
    Ok(raw.iter().filter_map(Number::as_u64).collect())
}

/// Snowflakes are sent as strings, like Discord does itself.
pub(crate) fn id_strings(ids: impl IntoIterator<Item = u64>) -> Vec<String> {
    ids.into_iter().map(|id| id.to_string()).collect()
}

/// Treats null like a missing field; pair with `#[serde(default)]`.
pub(crate) fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
    d: D,
) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Tells a field that is null from one that is missing; pair with `#[serde(default)]` on an
/// `Option<Option<T>>`.
pub(crate) fn given<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// A list that drops entries it cannot understand instead of failing the whole payload.
/// Only works on JSON text, not on `serde_json::Value`.
pub(crate) fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let raw = Option::<Vec<&'de RawValue>>::deserialize(d)?.unwrap_or_default();
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        match serde_json::from_str(item.get()) {
            Ok(value) => out.push(value),
            Err(error) => {
                log::warn!("Skipping a malformed {} from Discord: {error}", std::any::type_name::<T>());
            }
        }
    }
    Ok(out)
}

/// An optional object that becomes `None` instead of failing the whole payload.
/// Only works on JSON text, not on `serde_json::Value`.
pub(crate) fn lenient_opt<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Option<T>, D::Error> {
    let Some(raw) = Option::<&'de RawValue>::deserialize(d)? else { return Ok(None) };
    match serde_json::from_str::<Option<T>>(raw.get()) {
        Ok(value) => Ok(value),
        Err(error) => {
            log::warn!("Ignoring a malformed {} from Discord: {error}", std::any::type_name::<T>());
            Ok(None)
        }
    }
}

/// A JSON object under construction. `opt` leaves unset keyword arguments out of the payload.
#[derive(Default, Clone, Debug)]
pub(crate) struct JsonMap(pub(crate) serde_json::Map<String, serde_json::Value>);

impl JsonMap {
    pub(crate) fn new() -> Self {
        Self::default()
    }
    pub(crate) fn put(&mut self, key: &str, value: impl Serialize) -> &mut Self {
        self.0.insert(key.to_owned(), serde_json::to_value(value).unwrap_or(serde_json::Value::Null));
        self
    }
    pub(crate) fn opt(&mut self, key: &str, value: &Option<impl Serialize>) -> &mut Self {
        if let Some(value) = value {
            self.put(key, value);
        }
        self
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<JsonMap> for serde_json::Value {
    fn from(map: JsonMap) -> Self {
        serde_json::Value::Object(map.0)
    }
}

impl Serialize for JsonMap {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Sample {
        #[serde(deserialize_with = "id")]
        id: u64,
        #[serde(default, deserialize_with = "opt_id")]
        parent: Option<u64>,
        #[serde(default, deserialize_with = "ids")]
        roles: Box<[u64]>,
        #[serde(default, deserialize_with = "lenient")]
        numbers: Vec<u8>,
        #[serde(default, deserialize_with = "nullable")]
        name: String,
    }

    #[test]
    fn helpers_accept_what_discord_sends() {
        let s: Sample =
            serde_json::from_str(r#"{"id":"80351110224678912","parent":null,"roles":["1",2],"numbers":[1,"x",3],"name":null,"new":{}}"#)
                .unwrap();
        assert_eq!((s.id, s.parent, &*s.roles), (80351110224678912, None, &[1, 2][..]));
        assert_eq!((s.numbers, s.name), (vec![1, 3], String::new()));
        assert!(serde_json::from_str::<Sample>(r#"{"id":"abc"}"#).is_err());
    }

    #[test]
    fn interned_strings_are_shared() {
        assert_eq!(intern("brand-new").as_ptr(), intern(&String::from("brand-new")).as_ptr());
    }

    #[test]
    fn json_map_separates_unset_from_null() {
        let mut map = JsonMap::new();
        map.opt("a", &None::<u8>).opt("b", &Some(None::<u8>)).opt("c", &Some(1));
        assert_eq!(serde_json::to_string(&map).unwrap(), r#"{"b":null,"c":1}"#);
    }
}
