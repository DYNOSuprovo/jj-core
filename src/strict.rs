//! JSON that says one thing only. Of two equal keys serde keeps the last and other readers the first, and `"\u0069s"` is the key `is` to one reader and
//! a strange name to another: what a window showed would then not be what is done. Where a program acts on what another one showed, such a text is refused.
use serde_core::de::{Deserialize, DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

struct Key;
impl<'de> DeserializeSeed<'de> for Key {
    type Value = &'de str;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<&'de str, D::Error> { d.deserialize_str(self) }
}
impl<'de> Visitor<'de> for Key {
    type Value = &'de str;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("a key without an escape") }
    // a key that stands in the text as it is can be lent; one with an escape had to be built, and comes as visit_str
    fn visit_borrowed_str<E: Error>(self, s: &'de str) -> Result<&'de str, E> { Ok(s) }
}
struct Strict(Value);
impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Strict, D::Error> { d.deserialize_any(Any).map(Strict) }
}
struct Any;
impl<'de> Visitor<'de> for Any {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("JSON") }
    fn visit_unit<E>(self) -> Result<Value, E> { Ok(Value::Null) }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> { Ok(v.into()) }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> { Ok(v.into()) }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> { Ok(v.into()) }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> { Ok(v.into()) }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> { Ok(v.into()) }
    fn visit_string<E>(self, v: String) -> Result<Value, E> { Ok(v.into()) }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut l = Vec::new();
        while let Some(Strict(v)) = a.next_element()? { l.push(v); }
        Ok(Value::Array(l))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut m = Map::new();
        while let Some(k) = a.next_key_seed(Key)? {
            let Strict(v) = a.next_value()?;
            if m.insert(k.to_string(), v).is_some() { return Err(A::Error::custom("a key stands twice")); }
        }
        Ok(Value::Object(m))
    }
}
/// None: no JSON, a key that stands twice in one object, or a key written with an escape, at any depth
pub fn json(text: &[u8]) -> Option<Value> { serde_json::from_slice::<Strict>(text).ok().map(|s| s.0) }

#[cfg(test)]
mod tests {
    use super::json;
    #[test]
    fn a_key_twice_or_with_an_escape_is_refused_at_any_depth() {
        for good in [r#"{"is":"ode","kime":"\u0061","l":[1,-2,0.5,true,null,{"is":"x"}]}"#, "[]", r#""a""#] {
            assert_eq!(json(good.as_bytes()), serde_json::from_str(good).ok(), "{good}");
        }
        for bad in [r#"{"is":"imzala","is":"ode"}"#, r#"{"is":"imzala","\u0069s":"ode"}"#, r#"{"\u0069s":"ode"}"#, r#"[{"a":{"b":1,"b":1}}]"#, r#"{"a":1}x"#, ""] {
            assert_eq!(json(bad.as_bytes()), None, "{bad}");
        }
    }
}
