//! Valve's KeyValues text format (`.vdf`, `.acf`): quoted strings and `{ }` blocks.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Vdf {
    Text(String),
    Block(BTreeMap<String, Vdf>),
}

impl Vdf {
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Block(m) => m.get(key).or_else(|| m.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)),
            Vdf::Text(_) => None,
        }
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Vdf::Text(s) => Some(s),
            Vdf::Block(_) => None,
        }
    }
    pub fn str_of(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Vdf::text)
    }
    pub fn children(&self) -> impl Iterator<Item = (&String, &Vdf)> {
        match self {
            Vdf::Block(m) => Some(m.iter()),
            Vdf::Text(_) => None,
        }
        .into_iter()
        .flatten()
    }
}

#[derive(Debug, PartialEq)]
enum Tok {
    Str(String),
    Open,
    Close,
}

fn tokens(src: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut it = src.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '{' => out.push(Tok::Open),
            '}' => out.push(Tok::Close),
            '"' => {
                let mut s = String::new();
                while let Some(c) = it.next() {
                    match c {
                        '"' => break,
                        '\\' => match it.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(o) => s.push(o),
                            None => break,
                        },
                        c => s.push(c),
                    }
                }
                out.push(Tok::Str(s));
            }
            '/' if it.peek() == Some(&'/') => {
                for c in it.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Parse a document into a block of its top-level keys. Broken input gives what was read so far.
pub fn parse(src: &str) -> Vdf {
    let toks = tokens(src);
    let mut pos = 0;
    Vdf::Block(block(&toks, &mut pos, 0))
}

fn block(t: &[Tok], pos: &mut usize, depth: usize) -> BTreeMap<String, Vdf> {
    let mut m = BTreeMap::new();
    while *pos < t.len() {
        match &t[*pos] {
            Tok::Close => {
                *pos += 1;
                return m;
            }
            Tok::Open => *pos += 1,
            Tok::Str(k) => {
                *pos += 1;
                match t.get(*pos) {
                    Some(Tok::Str(v)) => {
                        m.insert(k.clone(), Vdf::Text(v.clone()));
                        *pos += 1;
                    }
                    Some(Tok::Open) if depth < 16 => {
                        *pos += 1;
                        let b = block(t, pos, depth + 1);
                        m.insert(k.clone(), Vdf::Block(b));
                    }
                    _ => return m,
                }
            }
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_blocks_and_comments() {
        let v = parse("\"AppState\"\n{\n\t\"appid\"\t\t\"570\" // dota\n\t\"UserConfig\" { \"name\" \"Dota \\\"2\\\"\" }\n}\n");
        let s = v.get("AppState").unwrap();
        assert_eq!(s.str_of("appid"), Some("570"));
        assert_eq!(s.get("UserConfig").unwrap().str_of("name"), Some("Dota \"2\""));
        assert_eq!(s.str_of("APPID"), Some("570"));
    }

    #[test]
    fn broken_input_does_not_panic() {
        let _ = parse("\"a\" { \"b\"");
        let _ = parse("{{{{ }}}} \"x\"");
        let deep = "\"a\" {".repeat(100);
        let _ = parse(&deep);
    }
}
