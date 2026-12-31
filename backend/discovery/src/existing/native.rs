//! Collect conventional test declarations even when no execution adapter is
//! installed. A recognized native declaration does not imply runner support.

use super::Suite;
use regex::Regex;
use std::sync::LazyLock;

impl Suite<'_> {
    pub(super) fn native(&mut self, lang: &str) {
        static GO: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^func\s+((?:Test|Benchmark|Fuzz)[A-Z0-9_]\w*)\s*\(").unwrap()
        });
        static GTEST: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^(TEST(?:_F|_P)?|TYPED_TEST)\s*\(\s*(\w+)\s*,\s*(\w+)\s*\)").unwrap()
        });
        static TAP: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"^subtest\s+["']([^"']+)["']"#).unwrap());
        static TCL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"^test\s+(?:["{]([^"}]+)["}]|([\w.-]+))"#).unwrap());
        for i in 0..self.lines.len() {
            let text = self.lines[i].trim();
            let test = match lang {
                "go" => GO
                    .captures(text)
                    .map(|c| self.candidate("go", c[1].to_string(), i)),
                "cpp" | "c" => GTEST.captures(text).map(|c| {
                    let mut test = self.candidate("gtest", format!("{}.{}", &c[2], &c[3]), i);
                    if &c[1] != "TEST" {
                        test.fixtures.push(c[2].to_string());
                    }
                    test
                }),
                "perl" => TAP
                    .captures(text)
                    .map(|c| self.candidate("tap", c[1].to_string(), i)),
                "tcl" => TCL.captures(text).map(|c| {
                    let title = c.get(1).or_else(|| c.get(2)).unwrap().as_str();
                    self.candidate("tcl", title.to_owned(), i)
                }),
                _ => None,
            };
            if let Some(test) = test {
                self.record(test, i, self.block_end(i));
            }
        }
    }

    pub(super) fn jvm(&mut self) {
        static CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bclass\s+(\w+)").unwrap());
        static ANNO: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"^@(?:[.\w]+\.)?(?:Test|Property|ParameterizedTest|RepeatedTest|TestFactory)\b",
            )
            .unwrap()
        });
        static METHOD: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\b(?:void|fun|def)\s+(\w+)\s*\(").unwrap());
        let mut class = String::new();
        let mut start = None;
        for i in 0..self.lines.len() {
            let text = self.lines[i].trim();
            if let Some(c) = CLASS.captures(text) {
                class = format!("{}#", &c[1]);
            }
            if ANNO.is_match(text) {
                start.get_or_insert(i);
            }
            let Some(c) = METHOD.captures(text) else {
                continue;
            };
            let Some(first) = start
                .take()
                .or_else(|| c[1].starts_with("test").then_some(i))
            else {
                continue;
            };
            let test = self.candidate("junit", format!("{class}{}", &c[1]), i);
            self.record(test, first, self.block_end(i));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Inventory, existing::inspect};

    #[test]
    fn static_suite_hints_remain_distinct_from_runner_evidence() {
        let mut index = Inventory {
            blind: false,
            ..Inventory::default()
        };
        for (lang, text) in [
            (
                "java",
                "class StoreTests {\n  @ParameterizedTest\n  @CsvSource({\"a,1\"})\n  void sizes() {\n    assertEquals(1, size());\n  }\n}",
            ),
            ("cpp", "TEST_F(Fixture, Save) { EXPECT_EQ(1, state); }"),
            ("go", "func FuzzReader(f *testing.F) {\n  f.Fuzz(read)\n}"),
            ("tcl", "test {loads a value} {\n  assert_equal 1 [load]\n}"),
            ("perl", "subtest 'reads' => sub {\n  ok(1, 'read');\n};"),
        ] {
            inspect(&mut index, lang, lang, text);
        }
        assert_eq!(index.tests.len(), 5);
        let found = |id: &str| index.tests.iter().find(|t| t.native_id == id).unwrap();
        assert_eq!(found("StoreTests#sizes").variants.len(), 1);
        assert_eq!(found("Fixture.Save").fixtures, ["Fixture"]);
        assert_eq!(found("FuzzReader").methods, ["fuzz"]);
        assert_eq!(found("loads a value").checks.len(), 1);
        assert_eq!(found("reads").checks.len(), 1);
    }
}
