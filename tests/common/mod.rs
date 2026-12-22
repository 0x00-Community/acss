#![allow(dead_code)]

pub mod expectations;
pub mod html;

use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub enum Value {
    Str(String),
    Num(i64),
    Arr(Vec<Value>),
    Obj(BTreeMap<String, Value>),
}

pub struct Js<'a> {
    pub s: &'a [u8],
    pub i: usize,
}

impl Js<'_> {
    pub fn skip(&mut self) {
        loop {
            while self.i < self.s.len() && (self.s[self.i] as char).is_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"//") {
                while self.i < self.s.len() && self.s[self.i] != b'\n' {
                    self.i += 1;
                }
            } else if self.s[self.i..].starts_with(b"/*") {
                self.i += 2;
                while !self.s[self.i..].starts_with(b"*/") {
                    self.i += 1;
                }
                self.i += 2;
            } else {
                return;
            }
        }
    }

    pub fn value(&mut self) -> Value {
        self.literal().unwrap_or_else(|| panic!("not a literal at byte {}", self.i))
    }

    pub fn literal(&mut self) -> Option<Value> {
        self.skip();
        match *self.s.get(self.i)? {
            b'[' => {
                self.i += 1;
                let mut items = vec![];
                loop {
                    self.skip();
                    if *self.s.get(self.i)? == b']' {
                        self.i += 1;
                        return Some(Value::Arr(items));
                    }
                    items.push(self.literal()?);
                    self.skip();
                    if *self.s.get(self.i)? == b',' {
                        self.i += 1;
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut map = BTreeMap::new();
                loop {
                    self.skip();
                    if *self.s.get(self.i)? == b'}' {
                        self.i += 1;
                        return Some(Value::Obj(map));
                    }
                    let start = self.i;
                    while *self.s.get(self.i)? != b':' {
                        self.i += 1;
                    }
                    let key = std::str::from_utf8(&self.s[start..self.i]).ok()?.trim().trim_matches(['"', '\'']).to_owned();
                    self.i += 1;
                    let v = self.literal()?;
                    map.insert(key, v);
                    self.skip();
                    if *self.s.get(self.i)? == b',' {
                        self.i += 1;
                    }
                }
            }
            b'"' | b'\'' => {
                let quote = self.s[self.i];
                self.i += 1;
                let mut out = Vec::new();
                while *self.s.get(self.i)? != quote {
                    if self.s[self.i] == b'\\' {
                        self.i += 1;
                        match *self.s.get(self.i)? {
                            b'n' => out.push(b'\n'),
                            b't' => out.push(b'\t'),
                            b'r' => out.push(b'\r'),
                            b'f' => out.push(0x0c),
                            b'v' => out.push(0x0b),
                            b'b' => out.push(0x08),
                            b'0' => out.push(0),
                            b'\n' => {}
                            b'u' => {
                                let hex = std::str::from_utf8(self.s.get(self.i + 1..self.i + 5)?).ok()?;
                                let c = char::from_u32(u32::from_str_radix(hex, 16).ok()?)?;
                                out.extend(c.to_string().as_bytes());
                                self.i += 4;
                            }
                            b'x' => {
                                let hex = std::str::from_utf8(self.s.get(self.i + 1..self.i + 3)?).ok()?;
                                let c = char::from_u32(u32::from_str_radix(hex, 16).ok()?)?;
                                out.extend(c.to_string().as_bytes());
                                self.i += 2;
                            }
                            other => out.push(other),
                        }
                    } else {
                        out.push(self.s[self.i]);
                    }
                    self.i += 1;
                }
                self.i += 1;
                Some(Value::Str(String::from_utf8(out).ok()?))
            }
            _ => {
                let mut total = 0;
                loop {
                    self.skip();
                    let start = self.i;
                    while self.i < self.s.len() && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_') {
                        self.i += 1;
                    }
                    let word = std::str::from_utf8(&self.s[start..self.i]).ok()?;
                    total |= match word {
                        "TEST_QSA" => 0x01,
                        "TEST_FIND" => 0x04,
                        "TEST_MATCH" => 0x10,
                        "true" => 1,
                        "false" | "null" | "undefined" => 0,
                        n => n.parse::<i64>().ok()?,
                    };
                    self.skip();
                    if self.s.get(self.i) == Some(&b'|') {
                        self.i += 1;
                    } else {
                        return Some(Value::Num(total));
                    }
                }
            }
        }
    }
}

pub fn array(source: &str, name: &str) -> Vec<Value> {
    let start = source.find(&format!("var {name} = [")).unwrap() + format!("var {name} = ").len();
    let mut js = Js { s: source.as_bytes(), i: start };
    match js.value() {
        Value::Arr(items) => items,
        _ => panic!(),
    }
}

pub fn field<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Obj(m) => m.get(key),
        _ => None,
    }
}

pub fn string(v: &Value, key: &str) -> String {
    match field(v, key) {
        Some(Value::Str(s)) => s.clone(),
        other => panic!("{key}: {other:?}"),
    }
}

pub fn strings(v: &Value, key: &str) -> Vec<String> {
    match field(v, key) {
        Some(Value::Arr(items)) => items.iter().map(|i| if let Value::Str(s) = i { s.clone() } else { panic!() }).collect(),
        None => vec![],
        other => panic!("{key}: {other:?}"),
    }
}
