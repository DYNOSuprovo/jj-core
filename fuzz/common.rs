// Shared helpers for the fuzz targets (included with #[path = "../common.rs"]; not a target itself).
#![allow(dead_code)]
use jj_core::chain::State;
use serde_json::Value;

/// JSON from the fuzz input, or None
pub fn json_of(data: &[u8]) -> Option<Value> {
    serde_json::from_slice(data).ok()
}
/// a value from the input: JSON if it parses, otherwise the bytes as a string
fn value_of(data: &[u8]) -> Value {
    json_of(data).unwrap_or_else(|| Value::String(String::from_utf8_lossy(data).into_owned()))
}
/// Structure-aware edit of a valid template, driven by the input: the first two bytes pick a field and an operation
/// (remove, replace with a value read from the rest of the input, add a key, move the key to the end, or descend one level and repeat).
pub fn edit(template: &Value, data: &[u8]) -> Value {
    let mut out = template.clone();
    edit_in(&mut out, data, 0);
    out
}
fn edit_in(v: &mut Value, data: &[u8], depth: usize) {
    if data.len() < 2 { return; }
    let (pick, op, rest) = (data[0] as usize, data[1], &data[2..]);
    let kind = match v { Value::Object(m) if !m.is_empty() => 1, Value::Array(a) if !a.is_empty() => 2, _ => 0 };
    if kind == 1 {
        let m = v.as_object_mut().unwrap();
        let k = m.keys().nth(pick % m.len()).unwrap().clone();
        match op % 5 {
            0 => { m.shift_remove(&k); }
            1 => { m.insert(k, value_of(rest)); }
            2 => { m.insert(String::from_utf8_lossy(rest).into_owned(), Value::Null); }
            3 => { let x = m.shift_remove(&k).unwrap(); m.insert(k, x); }
            _ => { if depth < 4 { edit_in(m.get_mut(&k).unwrap(), rest, depth + 1); } }
        }
    } else if kind == 2 {
        let a = v.as_array_mut().unwrap();
        let i = pick % a.len();
        match op % 4 {
            0 => { a.remove(i); }
            1 => { a[i] = value_of(rest); }
            2 => { let x = a[i].clone(); a.push(x); }
            _ => { if depth < 4 { edit_in(&mut a[i], rest, depth + 1); } }
        }
    } else {
        *v = value_of(rest);
    }
}
/// supply == sum of balances and no negative balance
pub fn sum_ok(d: &State) -> bool {
    d.balance.values().sum::<i64>() + d.swaps.total() == d.supply && d.balance.values().all(|b| *b >= 0)
}
/// After a single apply_tx (outside a block) the fee has left the sender but is paid to the miner only by the block: supply
/// exceeds the balances by exactly 0 or the tx's fee (same rule as tests/fuzz_smoke.rs).
pub fn sum_ok_with_fee(d: &State, t: &Value) -> bool {
    let held = d.supply - d.balance.values().sum::<i64>() - d.swaps.total();
    (held == 0 || held == jj_core::chain::tx_fee(t)) && d.balance.values().all(|b| *b >= 0)
}
