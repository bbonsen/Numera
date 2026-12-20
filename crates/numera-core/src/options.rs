//! Name-value arguments for builtins: `cellfun(f, c, "UniformOutput", false)`.
//!
//! [`name_values`] reads trailing `name, value` pairs the way MATLAB does: names are
//! case-insensitive and may be shortened to any unique prefix, and an unknown or
//! ambiguous name is an error that lists the valid ones. [`split_options`] finds where
//! the options start after a builtin's positional arguments.

use crate::error::{Error, Result};
use crate::value::Value;

/// The name-value pairs given to a builtin, under the canonical spelling of each name.
#[derive(Debug, Default)]
pub struct NameValues {
    pairs: Vec<(&'static str, Value)>,
}

impl NameValues {
    /// The value given for `name` (the last one if it was given twice), if any.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.pairs.iter().rev().find(|(n, _)| *n == name).map(|(_, v)| v)
    }
    /// A true/false option.
    pub fn flag(&self, name: &str, default: bool) -> bool {
        self.get(name).map_or(default, Value::is_true)
    }
    /// A text option, such as `"KeyType", "double"`.
    pub fn text(&self, name: &str) -> Result<Option<String>> {
        match self.get(name) {
            None => Ok(None),
            Some(v) => v.text().map(|s| Some(s.to_string())).ok_or_else(|| Error::msg(format!("the value of \"{name}\" must be text, got a {}", v.type_name()))),
        }
    }
    /// Was `name` given?
    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

/// The canonical name that `given` stands for: an exact match (ignoring case) or the one
/// name it is a prefix of. None if nothing matches; an error if several do.
pub fn match_name(given: &str, names: &[&'static str]) -> Result<Option<&'static str>> {
    if let Some(n) = names.iter().find(|n| n.eq_ignore_ascii_case(given)) {
        return Ok(Some(n));
    }
    let lower = given.to_ascii_lowercase();
    let hits: Vec<&'static str> = names.iter().copied().filter(|n| !given.is_empty() && n.to_ascii_lowercase().starts_with(&lower)).collect();
    match hits.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        many => Err(Error::msg(format!("\"{given}\" is ambiguous: it could be {}", many.join(" or ")))),
    }
}

/// Read `args` as `name, value, name, value, …` with names from `names`.
pub fn name_values(args: &[Value], names: &[&'static str]) -> Result<NameValues> {
    if !args.len().is_multiple_of(2) {
        return Err(Error::msg("options come in name-value pairs, but one value is missing")
            .hint(format!("e.g. \"{}\", value", names.first().copied().unwrap_or("Name"))));
    }
    let mut out = NameValues::default();
    for pair in args.chunks(2) {
        let Some(given) = pair[0].text() else {
            return Err(Error::msg(format!("expected an option name, got a {}", pair[0].type_name())).hint(format!("the options are {}", names.join(", "))));
        };
        match match_name(given, names)? {
            Some(n) => out.pairs.push((n, pair[1].clone())),
            None => return Err(Error::msg(format!("unknown option \"{given}\"")).hint(format!("the options are {}", names.join(", ")))),
        }
    }
    Ok(out)
}

/// Where trailing options start in `args`: the smallest index `k >= first` such that
/// `args[k..]` is a run of `name, value` pairs with names from `names`.
pub fn split_options(args: &[Value], first: usize, names: &[&'static str]) -> usize {
    let mut k = args.len();
    while k >= first + 2 && args[k - 2].text().is_some_and(|t| matches!(match_name(t, names), Ok(Some(_)))) {
        k -= 2;
    }
    k
}

/// Positional arguments and the name-value options after them.
pub fn positional_and_options(args: &[Value], first: usize, names: &[&'static str]) -> Result<(Vec<Value>, NameValues)> {
    let k = split_options(args, first, names);
    Ok((args[..k].to_vec(), name_values(&args[k..], names)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Value {
        Value::Char(s.into())
    }

    #[test]
    fn names_match_ignoring_case_and_by_unique_prefix() {
        let names = ["UniformOutput", "ErrorHandler"];
        assert_eq!(match_name("uniformoutput", &names).unwrap(), Some("UniformOutput"));
        assert_eq!(match_name("Uni", &names).unwrap(), Some("UniformOutput"));
        assert_eq!(match_name("x", &names).unwrap(), None);
        assert!(match_name("Key", &["KeyType", "KeyName"]).is_err());
        let o = name_values(&[t("uni"), Value::boolean(false)], &names).unwrap();
        assert!(!o.flag("UniformOutput", true));
        assert!(name_values(&[t("bogus"), Value::scalar(1.0)], &names).unwrap_err().hint.unwrap().contains("UniformOutput"));
        assert!(name_values(&[t("UniformOutput")], &names).is_err());
    }

    #[test]
    fn options_split_off_the_end() {
        let names = ["UniformOutput"];
        let args = [Value::scalar(1.0), t("x"), t("UniformOutput"), Value::boolean(false)];
        assert_eq!(split_options(&args, 1, &names), 2);
        assert_eq!(split_options(&args[..2], 1, &names), 2);
    }
}
