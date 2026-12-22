use std::collections::HashMap;
use std::fs;

use omegaflow::json::{JsonVal, parse_json};

fn obj_of(value: &JsonVal) -> Option<&HashMap<String, JsonVal>> {
    match value {
        JsonVal::Obj(map) => Some(map),
        _ => None,
    }
}

fn string_of(value: &JsonVal) -> Option<&str> {
    match value {
        JsonVal::Str(s) => Some(s),
        _ => None,
    }
}

fn nonempty(map: &HashMap<String, JsonVal>, key: &str) -> bool {
    map.get(key)
        .and_then(string_of)
        .is_some_and(|s| !s.trim().is_empty())
}

fn present(map: &HashMap<String, JsonVal>, key: &str) -> bool {
    map.get(key).is_some_and(|v| !matches!(v, JsonVal::Null))
}

fn is_sha256(value: &JsonVal) -> bool {
    let Some(text) = string_of(value) else {
        return false;
    };
    let Some(hex) = text.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64
        && hex
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn is_url(value: &JsonVal) -> bool {
    string_of(value).is_some_and(|s| s.starts_with("http://") || s.starts_with("https://"))
}

struct Check {
    failures: Vec<String>,
}

impl Check {
    fn fail(&mut self, file: &str, where_: &str, message: &str) {
        let at = if where_.is_empty() {
            file.to_string()
        } else {
            format!("{file} {where_}")
        };
        self.failures.push(format!("{at}: {message}"));
    }

    fn series(
        &mut self,
        file: &str,
        index: usize,
        value: &JsonVal,
        top: &HashMap<String, JsonVal>,
    ) {
        let at = format!("series[{index}]");
        let Some(series) = obj_of(value) else {
            self.fail(file, &at, "keine Reihe (Objekt erwartet)");
            return;
        };

        match series.get("observedProperty").and_then(obj_of) {
            Some(prop) if nonempty(prop, "key") && nonempty(prop, "name") => {}
            _ => self.fail(file, &at, "observedProperty braucht key und name"),
        }
        if !nonempty(series, "procedure") {
            self.fail(file, &at, "procedure fehlt");
        }
        if !nonempty(series, "unit") {
            self.fail(file, &at, "unit fehlt");
        }
        if !present(series, "phenomenonTime") {
            self.fail(file, &at, "phenomenonTime fehlt");
        }
        if !series.contains_key("temporalResolution") {
            self.fail(file, &at, "temporalResolution fehlt (null erlaubt)");
        }

        let method = series.get("method").and_then(string_of).unwrap_or("");
        if !matches!(method, "copied" | "evaluated" | "fitted") {
            self.fail(
                file,
                &at,
                &format!("method muss copied, evaluated oder fitted sein, nicht {method:?}"),
            );
        }
        if method == "fitted" {
            match series.get("residual").and_then(obj_of) {
                Some(residual) if residual.contains_key("value") && nonempty(residual, "unit") => {}
                _ => self.fail(file, &at, "fitted ohne residual (value und unit)"),
            }
        }
        if matches!(method, "evaluated" | "fitted") {
            let has_version = series
                .get("procedure")
                .and_then(string_of)
                .is_some_and(|s| s.chars().any(|c| c.is_ascii_digit()));
            if !has_version {
                self.fail(
                    file,
                    &at,
                    "evaluated/fitted braucht Verfahren mit Version oder Parameter",
                );
            }
        }

        match series.get("transforms") {
            Some(JsonVal::Arr(items)) => {
                for (i, item) in items.iter().enumerate() {
                    let Some(transform) = obj_of(item) else {
                        self.fail(file, &format!("{at}.transforms[{i}]"), "kein Objekt");
                        continue;
                    };
                    if !nonempty(transform, "kind") {
                        self.fail(file, &format!("{at}.transforms[{i}]"), "kind fehlt");
                    }
                }
            }
            _ => self.fail(file, &at, "transforms fehlt (leere Liste erlaubt)"),
        }

        let mut has_value = false;
        match series.get("samples") {
            Some(JsonVal::Arr(samples)) if !samples.is_empty() => {
                for (i, sample) in samples.iter().enumerate() {
                    let sat = format!("{at}.samples[{i}]");
                    let Some(sample) = obj_of(sample) else {
                        self.fail(file, &sat, "Sample ist kein Objekt");
                        continue;
                    };
                    if !nonempty(sample, "t") {
                        self.fail(file, &sat, "t fehlt");
                    }
                    match sample.get("value") {
                        Some(JsonVal::Null) => {}
                        Some(JsonVal::Num(_)) => has_value = true,
                        Some(JsonVal::Arr(items))
                            if !items.is_empty()
                                && items.iter().all(|v| matches!(v, JsonVal::Num(_))) =>
                        {
                            has_value = true;
                        }
                        Some(_) => {
                            self.fail(file, &sat, "value muss Zahl, Zahlenvektor oder null sein")
                        }
                        None => self.fail(file, &sat, "value fehlt (null erlaubt)"),
                    }
                }
            }
            _ => self.fail(file, &at, "samples fehlt oder ist leer"),
        }

        let status = series.get("resultStatus").and_then(string_of).unwrap_or("");
        if !matches!(status, "measured" | "pending") {
            self.fail(file, &at, "resultStatus muss measured oder pending sein");
        }
        if status == "pending" && has_value {
            self.fail(file, &at, "pending, aber ein Sample traegt einen Wert");
        }

        if has_value {
            for field in ["frame", "center", "timeScale"] {
                if !present(top, field) {
                    self.fail(
                        file,
                        &at,
                        &format!("{field} fehlt am Satz, obwohl Werte vorliegen"),
                    );
                }
            }
        }
    }

    fn record(&mut self, file: &str) {
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) => {
                self.fail(file, "", &format!("liest nicht: {e}"));
                return;
            }
        };
        let Some(root) = parse_json(&text) else {
            self.fail(file, "", "kein JSON");
            return;
        };
        let Some(top) = obj_of(&root) else {
            self.fail(file, "", "Wurzel ist kein Objekt");
            return;
        };

        for key in ["id", "version", "citation"] {
            if !nonempty(top, key) {
                self.fail(file, "", &format!("{key} fehlt"));
            }
        }
        if !present(top, "featureOfInterest") {
            self.fail(file, "", "featureOfInterest fehlt");
        }
        if !present(top, "timeScale") {
            self.fail(file, "", "timeScale fehlt");
        }
        if !present(top, "resultTime") {
            self.fail(file, "", "resultTime fehlt");
        }

        match top.get("provenance").and_then(obj_of) {
            Some(prov) => {
                for key in [
                    "accessURL",
                    "checksum",
                    "publisher",
                    "mediaType",
                    "retrievedAt",
                    "wasGeneratedBy",
                ] {
                    if !nonempty(prov, key) {
                        self.fail(file, "", &format!("provenance.{key} fehlt"));
                    }
                }
                if !prov.get("checksum").is_some_and(is_sha256) {
                    self.fail(file, "", "checksum ist nicht sha256:<64 hex>");
                }
            }
            None => self.fail(file, "", "provenance fehlt"),
        }

        match top.get("license").and_then(obj_of) {
            Some(license) => {
                if !nonempty(license, "id") {
                    self.fail(file, "", "license.id fehlt");
                }
                if !license.get("url").is_some_and(is_url) {
                    self.fail(file, "", "license.url fehlt oder ist keine URL");
                }
            }
            None => self.fail(file, "", "license fehlt"),
        }

        match top.get("series") {
            Some(JsonVal::Arr(series)) if !series.is_empty() => {
                for (i, item) in series.iter().enumerate() {
                    self.series(file, i, item, top);
                }
            }
            _ => self.fail(file, "", "series fehlt oder ist leer"),
        }
    }
}

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    if files.is_empty() {
        println!("usage: record_check <satz.json> [...]");
        std::process::exit(2);
    }
    let mut check = Check {
        failures: Vec::new(),
    };
    for file in &files {
        check.record(file);
    }
    if check.failures.is_empty() {
        println!("record_check: {} Satz/Saetze gueltig", files.len());
        return;
    }
    for failure in &check.failures {
        eprintln!("record_check: {failure}");
    }
    eprintln!(
        "record_check: {} Befund(e) — der Satz ist nicht gueltig",
        check.failures.len()
    );
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_shape() {
        let good = JsonVal::Str(format!("sha256:{}", "a".repeat(64)));
        let short = JsonVal::Str("sha256:abc".to_string());
        let upper = JsonVal::Str(format!("sha256:{}", "A".repeat(64)));
        assert!(is_sha256(&good));
        assert!(!is_sha256(&short));
        assert!(!is_sha256(&upper));
    }

    #[test]
    fn url_shape() {
        assert!(is_url(&JsonVal::Str("https://example.org/x".into())));
        assert!(!is_url(&JsonVal::Str("ftp://example.org/x".into())));
    }
}
