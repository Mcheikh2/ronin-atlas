//! `tsconfig.json` is JSON with comments and trailing commas. This strips both, keeping strings intact,
//! so `serde_json` can read it.

/// Removes `//` and `/* */` comments and trailing commas outside of strings.
pub fn strip(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            if c == b'\\' && i + 1 < bytes.len() {
                out.push_str(&input[i..i + 2]);
                i += 2;
                continue;
            }
            if c == b'"' {
                in_string = false;
            }
            let ch_len = utf8_len(c);
            out.push_str(&input[i..i + ch_len]);
            i += ch_len;
            continue;
        }
        match c {
            b'"' => {
                in_string = true;
                out.push('"');
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
            }
            b',' => {
                // Drop the comma when the next significant character closes an object or array.
                let mut j = i + 1;
                loop {
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if bytes.get(j) == Some(&b'/') && bytes.get(j + 1) == Some(&b'/') {
                        while j < bytes.len() && bytes[j] != b'\n' {
                            j += 1;
                        }
                        continue;
                    }
                    if bytes.get(j) == Some(&b'/') && bytes.get(j + 1) == Some(&b'*') {
                        j += 2;
                        while j + 1 < bytes.len() && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                            j += 1;
                        }
                        j += 2;
                        continue;
                    }
                    break;
                }
                if !matches!(bytes.get(j), Some(b'}') | Some(b']')) {
                    out.push(',');
                }
                i += 1;
            }
            _ => {
                let ch_len = utf8_len(c);
                out.push_str(&input[i..i + ch_len]);
                i += ch_len;
            }
        }
    }
    out
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

/// Parses JSON-with-comments, returning `None` when it is not valid even after stripping.
pub fn parse(input: &str) -> Option<serde_json::Value> {
    serde_json::from_str(&strip(input)).ok()
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn reads_tsconfig_style_json() {
        let v = parse(
            r#"{
              // comment
              "compilerOptions": {
                "baseUrl": ".", /* inline */
                "paths": { "@/*": ["src/*"], "url//x": ["a/*b"], },
              },
              "include": ["src/**/*", ],
            }"#,
        )
        .expect("valid");
        assert_eq!(v["compilerOptions"]["baseUrl"], ".");
        assert_eq!(v["compilerOptions"]["paths"]["@/*"][0], "src/*");
        assert_eq!(v["compilerOptions"]["paths"]["url//x"][0], "a/*b");
        assert_eq!(v["include"].as_array().map(|a| a.len()), Some(1));
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("{ not json").is_none());
    }
}
