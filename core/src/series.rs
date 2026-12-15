//! Series and authors in the library: which books belong together, in what order, and which
//! series names look like spellings of one series. See `docs/LIBRARY.md`.
//!
//! The same series often comes under several names ("Discworld", "The Discworld Series",
//! "discworld #3"). The library never merges them on its own: [`plan`] suggests it, one series at
//! a time, and the person's answer (combine, or keep apart) comes back in `choices`.

use std::collections::{BTreeMap, HashMap};

use crate::json::{self, Value, string};

/// Letters with accents and a few ligatures as plain letters, for comparing names.
fn fold(c: char) -> &'static str {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ś' | 'š' | 'ș' => "s",
        'ź' | 'ż' | 'ž' => "z",
        'ł' => "l",
        'ř' => "r",
        'ť' | 'ț' => "t",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'þ' => "th",
        _ => "",
    }
}

/// The words of a name: lower case, accents and punctuation removed, `&` as "and".
fn words(name: &str) -> Vec<String> {
    let mut plain = String::new();
    for c in name.to_lowercase().chars() {
        let f = fold(c);
        if !f.is_empty() {
            plain.push_str(f);
        } else if c == '&' {
            plain.push_str(" and ");
        } else if c.is_alphanumeric() {
            plain.push(c);
        } else if c != '\'' && c != '’' {
            plain.push(' ');
        }
    }
    plain.split_whitespace().map(str::to_string).collect()
}

/// Words that say "this is a series" rather than which one.
const SERIES_WORDS: [&str; 15] = [
    "series", "serie", "saga", "trilogy", "cycle", "sequence", "mysteries", "mystery", "novels", "books", "reihe", "zyklus", "trilogie",
    "collection", "duology",
];
const ARTICLES: [&str; 9] = ["the", "a", "an", "der", "die", "das", "le", "la", "les"];
const NUMBER_WORDS: [&str; 9] = ["book", "vol", "volume", "band", "tome", "no", "part", "teil", "nr"];

/// What two spellings of one series have in common: "The Discworld Series", "Discworld #3"
/// and "discworld" all give "discworld".
pub fn key(name: &str) -> String {
    let mut w = words(name);
    // A number at the end, maybe after "book" or "vol.": the book's place, not the name.
    loop {
        match w.last() {
            Some(last) if last.chars().all(|c| c.is_ascii_digit()) && w.len() > 1 => {
                w.pop();
                if w.last().is_some_and(|l| NUMBER_WORDS.contains(&l.as_str())) && w.len() > 1 {
                    w.pop();
                }
            }
            Some(last) if SERIES_WORDS.contains(&last.as_str()) && w.len() > 1 => {
                w.pop();
            }
            _ => break,
        }
    }
    if w.len() > 1 && ARTICLES.contains(&w[0].as_str()) {
        w.remove(0);
    }
    w.concat()
}

/// For sorting by author: family name first, so "Terry Pratchett" and "Pratchett, Terry" sort
/// together under P. Lower case, accents removed.
pub fn author_sort(name: &str) -> String {
    let name = name.trim();
    if let Some((family, given)) = name.split_once(',') {
        let mut w = words(family);
        w.extend(words(given));
        return w.join(" ");
    }
    let mut w = words(name);
    // "Jr." and the like stay after the family name.
    let suffix = match w.last().map(String::as_str) {
        Some("jr" | "sr" | "ii" | "iii" | "iv") if w.len() > 2 => w.pop(),
        _ => None,
    };
    if w.len() > 1 {
        let family = w.pop().unwrap();
        w.insert(0, family);
    }
    if let Some(s) = suffix {
        w.push(s);
    }
    w.join(" ")
}

/// For sorting titles and series names: lower case, accents and a leading article removed.
pub fn title_sort(name: &str) -> String {
    let mut w = words(name);
    if w.len() > 1 && ARTICLES.contains(&w[0].as_str()) {
        w.remove(0);
    }
    w.join(" ")
}

/// A series number as people write it: 3, 2.5.
pub fn number(index: f64) -> String {
    if index.fract() == 0.0 && index.abs() < 1e9 { format!("{}", index as i64) } else { format!("{index}") }
}

/// One book for [`plan`].
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub series: String,
    pub index: Option<f64>,
}

/// The person's answers to earlier suggestions: spellings to show as another (combine), and
/// series keys to stop suggesting (keep apart).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    pub combine: HashMap<String, String>,
    pub apart: Vec<String>,
}

impl Choices {
    /// `{"combine":{"spelling":"shown as"},"apart":["key"]}`; anything else is no choices.
    pub fn parse(text: &str) -> Choices {
        let Some(v) = json::parse(text) else { return Choices::default() };
        let mut out = Choices::default();
        if let Some(Value::Obj(map)) = v.get("combine") {
            for (k, val) in map {
                if let Value::Str(s) = val
                    && !s.trim().is_empty()
                {
                    out.combine.insert(k.clone(), s.clone());
                }
            }
        }
        if let Some(Value::Arr(a)) = v.get("apart") {
            out.apart = a.iter().filter_map(|x| if let Value::Str(s) = x { Some(s.clone()) } else { None }).collect();
        }
        out
    }

    /// The person's answer to a suggestion: show every spelling as `into`, or stop asking.
    pub fn answer(&mut self, s: &Suggestion, combine: bool) {
        if combine {
            for n in s.names.iter().filter(|n| **n != s.into) {
                self.combine.insert(n.clone(), s.into.clone());
            }
        } else if !self.apart.contains(&s.key) {
            self.apart.push(s.key.clone());
        }
    }

    /// The choices as [`Choices::parse`] reads them, on one line.
    pub fn json(&self) -> String {
        let mut out = String::from("{\"combine\":{");
        let mut keys: Vec<&String> = self.combine.keys().collect();
        keys.sort();
        for (i, k) in keys.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            string(&mut out, k);
            out.push(':');
            string(&mut out, &self.combine[k]);
        }
        out.push_str("},\"apart\":[");
        for (i, k) in self.apart.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            string(&mut out, k);
        }
        out.push_str("]}");
        out
    }
}

/// Merging a suggested group: show every spelling as `into`.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub key: String,
    pub names: Vec<String>,
    pub into: String,
}

/// The library in series order, each book's series line, and at most one suggestion.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Book ids: each series together (series by name, books by number, then title), then the
    /// books without a series, by title.
    pub order: Vec<String>,
    /// "Discworld · 3" for books in a series.
    pub labels: BTreeMap<String, String>,
    pub suggestion: Option<Suggestion>,
}

/// Puts the library in series order, with the person's earlier choices applied, and finds the
/// first group of spellings that look like one series and haven't been answered yet.
pub fn plan(books: &[Entry], choices: &Choices) -> Plan {
    let shown = |s: &str| -> String {
        let s = s.trim();
        choices.combine.get(s).map(|c| c.trim().to_string()).unwrap_or_else(|| s.to_string())
    };
    // Spellings (after earlier choices) by key, with how many books use each.
    let mut by_key: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for b in books.iter().filter(|b| !b.series.trim().is_empty()) {
        let name = shown(&b.series);
        let k = key(&name);
        if k.is_empty() {
            continue;
        }
        *by_key.entry(k).or_default().entry(name).or_default() += 1;
    }
    let suggestion = by_key.iter().filter(|(k, names)| names.len() > 1 && !choices.apart.contains(k)).map(|(k, names)| {
        let mut list: Vec<(&String, &usize)> = names.iter().collect();
        // The spelling most books use; then the shorter; then alphabetical.
        list.sort_by(|a, b| b.1.cmp(a.1).then(a.0.chars().count().cmp(&b.0.chars().count())).then(a.0.cmp(b.0)));
        Suggestion { key: k.clone(), names: list.iter().map(|(n, _)| (*n).clone()).collect(), into: list[0].0.clone() }
    });
    let suggestion = suggestion.into_iter().next();

    let mut sorted: Vec<(&Entry, String)> = books.iter().map(|b| (b, if b.series.trim().is_empty() { String::new() } else { shown(&b.series) })).collect();
    sorted.sort_by(|(a, sa), (b, sb)| {
        let none = |s: &String| s.is_empty();
        none(sa)
            .cmp(&none(sb))
            .then_with(|| title_sort(sa).cmp(&title_sort(sb)))
            .then_with(|| sa.cmp(sb))
            .then_with(|| match (a.index, b.index) {
                (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| title_sort(&a.title).cmp(&title_sort(&b.title)))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut labels = BTreeMap::new();
    for (b, s) in &sorted {
        if !s.is_empty() {
            labels.insert(b.id.clone(), match b.index {
                Some(i) if i.is_finite() => format!("{s} · {}", number(i)),
                _ => s.clone(),
            });
        }
    }
    Plan { order: sorted.iter().map(|(b, _)| b.id.clone()).collect(), labels, suggestion }
}

/// For the apps: `books` is `[{"id","title","series","index"}]`, `choices` as in
/// [`Choices::parse`]. Answers `{"order":[ids],"labels":{id:"Discworld · 3"},
/// "suggestion":{"key","names":[…],"into"}|null}`.
pub fn plan_json(books: &str, choices: &str) -> String {
    let entries: Vec<Entry> = match json::parse(books) {
        Some(Value::Arr(items)) => items
            .iter()
            .filter_map(|b| {
                Some(Entry {
                    id: b.str("id")?.to_string(),
                    title: b.str("title").unwrap_or("").to_string(),
                    series: b.str("series").unwrap_or("").to_string(),
                    index: match b.get("index") {
                        Some(Value::Num(n)) if n.is_finite() => Some(*n),
                        _ => None,
                    },
                })
            })
            .collect(),
        _ => Vec::new(),
    };
    let p = plan(&entries, &Choices::parse(choices));
    let mut out = String::from("{\"order\":[");
    for (i, id) in p.order.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        string(&mut out, id);
    }
    out.push_str("],\"labels\":{");
    for (i, (id, l)) in p.labels.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        string(&mut out, id);
        out.push(':');
        string(&mut out, l);
    }
    out.push_str("},\"suggestion\":");
    match &p.suggestion {
        Some(s) => {
            out.push_str("{\"key\":");
            string(&mut out, &s.key);
            out.push_str(",\"names\":[");
            for (i, n) in s.names.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                string(&mut out, n);
            }
            out.push_str("],\"into\":");
            string(&mut out, &s.into);
            out.push('}');
        }
        None => out.push_str("null"),
    }
    out.push('}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str, title: &str, series: &str, index: Option<f64>) -> Entry {
        Entry { id: id.into(), title: title.into(), series: series.into(), index }
    }

    #[test]
    fn spellings_of_one_series_share_a_key() {
        for s in ["Discworld", "The Discworld Series", "discworld #3", "Discworld (Book 12)", "DISCWORLD saga", "Discworld, Vol. 2"] {
            assert_eq!(key(s), "discworld", "{s}");
        }
        assert_eq!(key("Inspector Rebus Mysteries"), key("Inspector Rebus"));
        assert_eq!(key("Les Rougon-Macquart"), key("Rougon Macquart"));
        assert_eq!(key("Brontë Sisters"), key("Bronte sisters"));
        assert_eq!(key("Harry Potter & the Order"), key("harry potter and the order"));
        // Different series stay different; a name that is only a number or a word stays.
        assert_ne!(key("Discworld"), key("Disc World War"));
        assert_eq!(key("1984"), "1984");
        assert_eq!(key("Series"), "series");
        assert_eq!(key("The Expanse"), "expanse");
    }

    #[test]
    fn authors_sort_by_family_name() {
        assert_eq!(author_sort("Terry Pratchett"), "pratchett terry");
        assert_eq!(author_sort("Pratchett, Terry"), "pratchett terry");
        assert_eq!(author_sort("J. R. R. Tolkien"), "tolkien j r r");
        assert_eq!(author_sort("Martin Luther King Jr."), "king martin luther jr");
        assert_eq!(author_sort("Émile Zola"), "zola emile");
        assert_eq!(author_sort("Plato"), "plato");
        assert_eq!(author_sort("  "), "");
        assert_eq!(title_sort("The Colour of Magic"), "colour of magic");
    }

    #[test]
    fn three_spellings_give_one_suggestion_and_choices_are_kept() {
        let books = vec![
            e("a", "The Colour of Magic", "Discworld", Some(1.0)),
            e("b", "Mort", "The Discworld Series", Some(4.0)),
            e("c", "Guards! Guards!", "discworld #8", Some(8.0)),
            e("d", "The Light Fantastic", "Discworld", Some(2.0)),
            e("e", "Leviathan Wakes", "The Expanse", Some(1.0)),
            e("f", "Emma", "", None),
            e("g", "Anna Karenina", "", None),
        ];
        let p = plan(&books, &Choices::default());
        let s = p.suggestion.clone().expect("one suggestion");
        assert_eq!(s.key, "discworld");
        assert_eq!(s.into, "Discworld", "the spelling most books use");
        assert_eq!(s.names, ["Discworld", "discworld #8", "The Discworld Series"]);
        // Not merged on its own: three series, in name order (articles ignored), then the rest.
        assert_eq!(p.order, ["a", "d", "c", "b", "e", "g", "f"]);
        assert_eq!(p.labels["a"], "Discworld · 1");
        assert_eq!(p.labels["b"], "The Discworld Series · 4");
        assert!(!p.labels.contains_key("f"));

        // Combined: one series in number order, no more suggestion.
        let mut c = Choices::default();
        for n in &s.names {
            c.combine.insert(n.clone(), s.into.clone());
        }
        let p = plan(&books, &c);
        assert_eq!(p.order, ["a", "d", "b", "c", "e", "g", "f"]);
        assert_eq!(p.labels["c"], "Discworld · 8");
        assert_eq!(p.suggestion, None);

        // Kept apart: not suggested again.
        let p = plan(&books, &Choices { apart: vec!["discworld".into()], ..Choices::default() });
        assert_eq!(p.suggestion, None);

        // Answers kept as JSON and read back the same.
        let mut c = Choices::default();
        c.answer(&s, true);
        c.answer(&Suggestion { key: "expanse".into(), names: vec![], into: String::new() }, false);
        c.answer(&Suggestion { key: "expanse".into(), names: vec![], into: String::new() }, false);
        assert_eq!(c.json(), r#"{"combine":{"The Discworld Series":"Discworld","discworld #8":"Discworld"},"apart":["expanse"]}"#);
        assert_eq!(Choices::parse(&c.json()), c);
    }

    #[test]
    fn json_in_and_out() {
        let out = plan_json(
            r#"[{"id":"1","title":"Mort","series":"Discworld","index":4},{"id":"2","title":"Eric","series":"discworld series","index":9.5},{"id":"3","title":"X"},{"title":"no id"}]"#,
            r#"{"combine":{"discworld series":"Discworld"},"apart":[]}"#,
        );
        let v = json::parse(&out).unwrap();
        let Some(Value::Arr(order)) = v.get("order") else { panic!("{out}") };
        assert_eq!(order.len(), 3);
        assert_eq!(v.get("labels").unwrap().str("2"), Some("Discworld · 9.5"));
        assert_eq!(v.get("suggestion"), Some(&Value::Null));
        // Rubbish in: an empty plan, never a failure.
        assert_eq!(plan_json("nope", "{"), r#"{"order":[],"labels":{},"suggestion":null}"#);
    }
}
