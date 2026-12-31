//! The one place Hangar names its YAML library.
//!
//! `serde_yaml` is unmaintained; `serde_norway` is its maintained fork with the same
//! API. Every other module goes through these functions, so swapping the library is
//! a change to this file only.

pub use serde_norway::Error;
pub use serde_norway::Value;

use serde::Deserializer;
use serde::de::{MapAccess, Visitor};

/// `s` as a double-quoted YAML scalar on one line. JSON string quoting is valid YAML, and escapes the characters below
/// U+0020; the others a YAML reader treats as a break or cannot hold raw (U+007F, U+0080 to U+009F including U+0085,
/// U+2028, U+2029, U+FFFE, U+FFFF) are written as `\uXXXX` too, so what is read back is what was written (#88 A05-F003).
pub fn quote(s: &str) -> String {
    serde_json::to_string(s)
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{FFFE}' | '\u{FFFF}') {
                format!("\\u{:04X}", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// Parse a YAML document into `T`.
pub fn from_str<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, Error> {
    serde_norway::from_str(text)
}

/// Run a seed over a single YAML document, without building a value first.
pub fn from_str_seed<'de, S: serde::de::DeserializeSeed<'de>>(text: &'de str, seed: S) -> Result<S::Value, Error> {
    use serde::de::Error as _;
    let mut docs = serde_norway::Deserializer::from_str(text);
    let first = docs.next().ok_or_else(|| Error::custom("the file is empty"))?;
    let out = seed.deserialize(first)?;
    if docs.next().is_some() {
        return Err(Error::custom("the file holds more than one YAML document"));
    }
    Ok(out)
}

/// Render `value` as a YAML document.
pub fn to_string<T: serde::Serialize>(value: &T) -> Result<String, Error> {
    serde_norway::to_string(value)
}

/// Convert an already-parsed YAML value into `T`.
pub fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, Error> {
    serde_norway::from_value(value)
}

/// Why [`guard`] refuses a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Guard {
    /// An alias would repeat text: the nodes and strings of the document add up to more than the text itself.
    Alias,
    /// A `!tag`.
    Tag,
    /// No document at all (an empty file, or only comments): nothing to expand.
    Empty,
    /// Not YAML at all.
    Other(String),
}

impl std::fmt::Display for Guard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Guard::Alias => f.write_str("a YAML alias repeats text; each text is written once"),
            Guard::Tag => f.write_str("a YAML `!tag` is not allowed here"),
            Guard::Empty => f.write_str("the file is empty"),
            Guard::Other(m) => f.write_str(m),
        }
    }
}

const ALIAS: &str = "ALIAS-REPEATS-TEXT";
const EMPTY: &str = "the file is empty";
const TAGGED: &str = "TAG-PRESENT";

/// Walk the one YAML document in `text` without building it, adding up the nodes and the length of every string (keys
/// included) as an alias would repeat them: a document that is written out once never has more than twice its bytes
/// (a bare `a:` is four), while
/// an alias bomb is refused after a bounded amount of work. Also refuses a tag. Export never writes an anchor, an alias
/// or a tag, so this refuses nothing Hangar made.
pub fn guard(text: &str) -> Result<(), Guard> {
    guard_with(text, STRICT)
}

/// What a text may add up to: `times` its own length and `plus` more.
#[derive(Clone, Copy)]
struct Budget {
    times: usize,
    plus: usize,
}

/// For a bundle, text an AI tool wrote and anything else from outside: a text written once never needs more.
const STRICT: Budget = Budget { times: 2, plus: 256 };
/// For the owner's own files, which may use an anchor and its aliases for real (an anchor that is most of a small file,
/// used a few times). An alias bomb still stops at a bounded multiple of its size.
const OWNER: Budget = Budget { times: 16, plus: 4096 };

fn guard_with(text: &str, b: Budget) -> Result<(), Guard> {
    let seen = std::cell::Cell::new(0);
    from_str_seed(text, Count { seen: &seen, limit: b.times * text.len() + b.plus }).map_err(|e| {
        let m = e.to_string();
        if m.contains(EMPTY) {
            Guard::Empty
        } else if m.contains(ALIAS) {
            Guard::Alias
        } else if m.contains(TAGGED) {
            Guard::Tag
        } else {
            Guard::Other(m)
        }
    })
}

/// [`from_str`] for text from outside (a bundle's inner files, a definition someone else wrote): the alias guard first,
/// and a text the guard cannot walk is refused with its own error, never parsed unguarded (a guard that fails open turns
/// itself off for whoever can make it fail).
pub fn from_str_guarded<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, Error> {
    from_str_with(text, STRICT)
}

/// [`from_str_guarded`] for the owner's own files: the same guard with a looser budget, so an anchor used a few times in
/// a small file still loads. Never for a bundle, an AI tool's text or another home's.
pub fn from_str_owner<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, Error> {
    from_str_with(text, OWNER)
}

fn from_str_with<T: serde::de::DeserializeOwned>(text: &str, b: Budget) -> Result<T, Error> {
    use serde::de::Error as _;
    match guard_with(text, b) {
        // Nothing in an empty text for an alias to expand: `from_str` reads it as the empty value the caller allows.
        Ok(()) | Err(Guard::Empty) => from_str(text),
        // A text that is not YAML cannot be walked; with no `*` in it there is no alias to expand, so the typed parse
        // (which words the mistake best, and names every field it knows) is safe. With one, it is refused as it stands.
        Err(Guard::Other(_)) if !text.contains('*') => from_str(text),
        // The parser's own words for a stray `*` (it starts an alias) are bare: say what to do.
        Err(Guard::Other(m)) => Err(Error::custom(format!("{m} (a value that starts with `*` must be quoted)"))),
        Err(g) => Err(Error::custom(g.to_string())),
    }
}

/// Adds up the nodes and strings of a document (see [`guard`]).
struct Count<'a> {
    seen: &'a std::cell::Cell<usize>,
    limit: usize,
}

impl Count<'_> {
    fn add<E: serde::de::Error>(&self, n: usize) -> Result<(), E> {
        self.seen.set(self.seen.get() + n);
        if self.seen.get() > self.limit { Err(E::custom(ALIAS)) } else { Ok(()) }
    }
    fn child(&self) -> Count<'_> {
        Count { seen: self.seen, limit: self.limit }
    }
}

impl<'de> serde::de::DeserializeSeed<'de> for Count<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Count<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a YAML value")
    }
    // Every node costs one, and a string its length too: a legitimate file never has more nodes and bytes than it has bytes,
    // while an alias that repeats a list of nulls is paid for each repetition.
    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<(), E> {
        self.add(v.len() + 1)
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
        self.add(1)
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        self.add(1)
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        self.add(1)
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<(), E> {
        self.add(1)
    }
    fn visit_i128<E: serde::de::Error>(self, _: i128) -> Result<(), E> {
        self.add(1)
    }
    fn visit_u128<E: serde::de::Error>(self, _: u128) -> Result<(), E> {
        self.add(1)
    }
    fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> Result<(), E> {
        self.add(v.len() + 1)
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        self.add(1)
    }
    fn visit_none<E: serde::de::Error>(self) -> Result<(), E> {
        self.add(1)
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        serde::de::DeserializeSeed::deserialize(self, d)
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut s: A) -> Result<(), A::Error> {
        self.add(1)?;
        while s.next_element_seed(self.child())?.is_some() {}
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<(), A::Error> {
        self.add(1)?;
        while m.next_key_seed(self.child())?.is_some() {
            m.next_value_seed(self.child())?;
        }
        Ok(())
    }
    fn visit_enum<A: serde::de::EnumAccess<'de>>(self, _: A) -> Result<(), A::Error> {
        Err(serde::de::Error::custom(TAGGED))
    }
}

#[cfg(test)]
mod tests {
    /// Every kind of node the counter can be handed costs, whatever the parser emits, and a refusal reads plainly.
    #[test]
    fn the_counter_counts_every_kind_and_a_refusal_reads_plainly() {
        use super::{Count, Guard, guard};
        use serde::de::Visitor as _;
        type E = serde::de::value::Error;
        let seen = std::cell::Cell::new(0);
        let c = || Count { seen: &seen, limit: 100 };
        c().visit_bytes::<E>(b"abc").expect("bytes");
        c().visit_none::<E>().expect("none");
        assert_eq!(seen.get(), 5, "three bytes and their node, and a none");
        assert_eq!(format!("{}", &c() as &dyn serde::de::Expected), "a YAML value");
        assert!(Count { seen: &seen, limit: 4 }.visit_none::<E>().is_err(), "over the budget");
        assert_eq!(Guard::Empty.to_string(), "the file is empty");
        assert_eq!(Guard::Other("line 1: bad".into()).to_string(), "line 1: bad");
        assert!(matches!(guard("x: 1.5\ny: ~\n"), Ok(())), "floats and nulls are counted, not refused");
    }

    fn bomb() -> String {
        let mut s = format!("b0: &a0 [{}]\n", ["x"; 9].join(","));
        for i in 1..9 {
            let refs: Vec<String> = (0..9).map(|_| format!("*a{}", i - 1)).collect();
            s.push_str(&format!("b{i}: &a{i} [{}]\n", refs.join(",")));
        }
        s
    }

    /// #108 review F1: a scalar beyond 64 bits must not turn the guard off for the text after it.
    #[test]
    fn a_huge_number_first_does_not_open_the_guard_to_a_bomb_after_it() {
        for first in ["99999999999999999999", "-99999999999999999999"] {
            let text = format!("n: {first}\n{}", bomb());
            assert_eq!(super::guard(&text), Err(super::Guard::Alias), "{first}");
            let started = std::time::Instant::now();
            assert!(super::from_str_guarded::<super::Value>(&text).is_err(), "{first}");
            assert!(started.elapsed().as_secs() < 5);
        }
        // A text the guard cannot walk is refused, not parsed unguarded; an empty one is the empty value.
        assert!(super::from_str_guarded::<super::Value>("a: [1, 2\n").is_err());
        // A broken text with an alias in it is refused whole, never parsed unguarded; without one it is read for its mistake.
        let broken = format!("{}c: [\n", bomb());
        assert!(super::guard(&broken).is_err());
        assert!(super::from_str_guarded::<super::Value>(&broken).is_err());
        assert!(super::from_str_guarded::<super::Value>("!tagged x\n").is_err());
        assert!(super::from_str_guarded::<Option<super::Value>>("# only a comment\n").is_ok());
        assert!(super::from_str_guarded::<Option<super::Value>>("").is_ok());
    }

    /// #108 review 1.1: a stray `*` (it starts an alias) is told what to do.
    #[test]
    fn a_broken_text_with_a_star_says_to_quote_it() {
        let e = super::from_str_guarded::<super::Value>("pattern: *.md\nb: [\n").expect_err("broken");
        assert!(e.to_string().contains("must be quoted"), "{e}");
        let e = super::from_str_guarded::<super::Value>("a: [1\n").expect_err("broken");
        assert!(!e.to_string().contains("must be quoted"), "no star, no advice: {e}");
    }

    /// An owner's file with a small anchor and alias still loads.
    #[test]
    fn a_small_legitimate_anchor_still_loads() {
        let v: super::Value = super::from_str_guarded("base: &b { network: [api.example.org] }\nother: *b\n").expect("loads");
        assert_eq!(v["other"], v["base"]);
    }

    #[test]
    fn a_quoted_string_reads_back_as_written_whatever_it_holds() {
        for s in [
            "plain",
            "a: b # c",
            "line\nbreak\ttab",
            "a\u{85}b",
            "a\u{2028}b\u{2029}c",
            "x\u{7f}\u{80}\u{9f}y",
            "\u{fffe}\u{ffff}",
            "q\"uote\\",
            "é日本",
            "",
        ] {
            let q = super::quote(s);
            assert!(!q.chars().any(|c| c.is_control()), "{q:?}");
            assert_eq!(super::from_str::<String>(&q).as_deref().ok(), Some(s), "{q}");
        }
    }
}
