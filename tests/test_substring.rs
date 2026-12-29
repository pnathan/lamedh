use lamedh::{environment::Environment, eval_line};

fn reference_substring(s: &str, start: usize, end: Option<usize>) -> Result<String, ()> {
    let chars: Vec<char> = s.chars().collect();
    let len = chars.len();
    let start = start.min(len);
    let end = end.unwrap_or(len).min(len);
    if start > end {
        return Err(());
    }
    Ok(chars[start..end].iter().collect())
}

#[test]
fn substring_matches_reference_for_ascii_unicode_and_empty() {
    let env = Environment::new_with_builtins();
    for s in ["", "abc", "aé世界🎉z"] {
        for start in 0..=8 {
            for end in (0..=8).map(Some).chain(std::iter::once(None)) {
                let form = match end {
                    Some(end) => format!("(substring {s:?} {start} {end})"),
                    None => format!("(substring {s:?} {start})"),
                };
                let actual = eval_line(&form, &env);
                match reference_substring(s, start, end) {
                    Ok(expected) => assert_eq!(
                        actual,
                        format!("{expected:?}"),
                        "substring {s:?} {start} {end:?}"
                    ),
                    Err(()) => assert!(
                        actual.contains("substring start must not exceed end"),
                        "substring {s:?} {start} {end:?}: {actual}"
                    ),
                }
            }
        }
    }
}

#[test]
fn substring_index_errors_are_unchanged() {
    let env = Environment::new_with_builtins();
    let start = eval_line("(substring \"abc\" -1)", &env);
    assert!(
        start.contains("start must be a non-negative integer"),
        "{start}"
    );
    let end = eval_line("(substring \"abc\" 0 -1)", &env);
    assert!(end.contains("end must be a non-negative integer"), "{end}");
}
