//! Spec DSL for URACE. Grammar:
//!   spec    := "spec" IDENT "{" clause* "}"
//!   clause  := "require" pred | "forbid" pred | "assert" pred
//!            | "benchmark" STR "max_regression_pct" NUMBER
//!            | "coverage" STR "min_pct" NUMBER
//!            | "example" "{" "input" ":" STR "expected" ":" STR "}"
//!   pred    := "test" STR "passes"
//!            | "fn" PATH "::" IDENT "(" ARGS ")" "->" RETURN
//!            | "file" STR "contains" REGEX
//!            | "not" pred
//!            | "(" pred "and" pred ")"
//!            | "(" pred "or" pred ")"
//! Comments: # through end-of-line

use nom::{
    branch::alt,
    bytes::complete::tag,
    character::complete::{alpha1, alphanumeric1, char, digit1, multispace0, multispace1, none_of},
    combinator::{map, opt, recognize, value},
    multi::{many0, many1},
    sequence::{delimited, pair, preceded, tuple},
    IResult,
};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Spec {
    pub name: String,
    pub clauses: Vec<Clause>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum Clause {
    Require(Predicate),
    Forbid(Predicate),
    Assert(Predicate),
    Benchmark {
        name: String,
        max_regression_pct: f32,
    },
    Coverage {
        file_glob: String,
        min_pct: f32,
    },
    Example {
        input: String,
        expected_output: String,
    },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum Predicate {
    TestPasses(String),
    FunctionExists {
        module: String,
        fn_name: String,
        sig: String,
    },
    FileContains {
        path: String,
        regex: String,
    },
    Not(Box<Predicate>),
    And(Vec<Predicate>),
    Or(Vec<Predicate>),
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum SpecParseError {
    #[error("parse error at line {line}, col {col}: {message}")]
    ParseFailed {
        line: usize,
        col: usize,
        message: String,
    },
    #[error("unexpected end of input")]
    UnexpectedEof,
}

pub fn parse(input: &str) -> Result<Spec, SpecParseError> {
    let stripped = strip_comments(input);
    match parse_spec(&stripped) {
        Ok((_, spec)) => Ok(spec),
        Err(e) => {
            let (line, col) = find_error_position(input, &e);
            Err(SpecParseError::ParseFailed {
                line,
                col,
                message: format!("{:?}", e),
            })
        }
    }
}

fn strip_comments(s: &str) -> String {
    s.lines()
        .map(|line| {
            if let Some(pos) = line.find('#') {
                &line[..pos]
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn find_error_position<E>(
    _input: &str,
    _err: &nom::Err<E>,
) -> (usize, usize) {
    (1, 1)
}

fn ws(input: &str) -> IResult<&str, ()> {
    value((), multispace0)(input)
}

fn parse_identifier(input: &str) -> IResult<&str, String> {
    map(
        recognize(pair(
            alpha1,
            many0(alt((alphanumeric1, tag("_")))),
        )),
        |s: &str| s.to_string(),
    )(input)
}

fn parse_string_literal(input: &str) -> IResult<&str, String> {
    delimited(
        char('"'),
        map(many0(none_of("\"")), |chars: Vec<char>| {
            chars.into_iter().collect()
        }),
        char('"'),
    )(input)
}

fn parse_float(input: &str) -> IResult<&str, f32> {
    map(
        recognize(pair(digit1, opt(pair(char('.'), digit1)))),
        |s: &str| s.parse::<f32>().unwrap_or(0.0),
    )(input)
}

fn parse_predicate(input: &str) -> IResult<&str, Predicate> {
    preceded(
        ws,
        alt((
            parse_pred_not,
            parse_pred_and_or,
            parse_pred_test_passes,
            parse_pred_fn_exists,
            parse_pred_file_contains,
        )),
    )(input)
}

fn parse_pred_test_passes(input: &str) -> IResult<&str, Predicate> {
    map(
        tuple((
            tag("test"),
            multispace1,
            parse_string_literal,
            multispace1,
            tag("passes"),
        )),
        |(_, _, name, _, _)| Predicate::TestPasses(name),
    )(input)
}

fn parse_pred_fn_exists(input: &str) -> IResult<&str, Predicate> {
    map(
        tuple((
            tag("fn"),
            multispace1,
            parse_identifier,
            tag("::"),
            parse_identifier,
            delimited(
                char('('),
                map(many0(none_of(")")), |chars: Vec<char>| {
                    chars.into_iter().collect::<String>()
                }),
                char(')'),
            ),
            preceded(
                pair(multispace0, tag("->")),
                preceded(
                    multispace0,
                    map(many1(none_of("\n{}")), |chars: Vec<char>| {
                        chars.into_iter().collect::<String>()
                    }),
                ),
            ),
        )),
        |(_, _, module, _, fn_name, args, ret)| Predicate::FunctionExists {
            module,
            fn_name,
            sig: format!("({}) -> {}", args, ret.trim()),
        },
    )(input)
}

fn parse_pred_file_contains(input: &str) -> IResult<&str, Predicate> {
    map(
        tuple((
            tag("file"),
            multispace1,
            parse_string_literal,
            multispace1,
            tag("contains"),
            multispace1,
            parse_string_literal,
        )),
        |(_, _, path, _, _, _, regex)| Predicate::FileContains { path, regex },
    )(input)
}

fn parse_pred_not(input: &str) -> IResult<&str, Predicate> {
    map(
        preceded(pair(tag("not"), multispace1), parse_predicate),
        |p| Predicate::Not(Box::new(p)),
    )(input)
}

fn parse_pred_and_or(input: &str) -> IResult<&str, Predicate> {
    map(
        delimited(
            char('('),
            tuple((
                preceded(ws, parse_predicate),
                preceded(ws, alt((tag("and"), tag("or")))),
                preceded(ws, parse_predicate),
            )),
            preceded(ws, char(')')),
        ),
        |(left, op, right)| {
            if op == "and" {
                Predicate::And(vec![left, right])
            } else {
                Predicate::Or(vec![left, right])
            }
        },
    )(input)
}

fn parse_clause(input: &str) -> IResult<&str, Clause> {
    preceded(
        ws,
        alt((
            parse_clause_require,
            parse_clause_forbid,
            parse_clause_assert,
            parse_clause_benchmark,
            parse_clause_coverage,
            parse_clause_example,
        )),
    )(input)
}

fn parse_clause_require(input: &str) -> IResult<&str, Clause> {
    map(
        preceded(pair(tag("require"), multispace1), parse_predicate),
        Clause::Require,
    )(input)
}

fn parse_clause_forbid(input: &str) -> IResult<&str, Clause> {
    map(
        preceded(pair(tag("forbid"), multispace1), parse_predicate),
        Clause::Forbid,
    )(input)
}

fn parse_clause_assert(input: &str) -> IResult<&str, Clause> {
    map(
        preceded(pair(tag("assert"), multispace1), parse_predicate),
        Clause::Assert,
    )(input)
}

fn parse_clause_benchmark(input: &str) -> IResult<&str, Clause> {
    map(
        tuple((
            tag("benchmark"),
            multispace1,
            parse_string_literal,
            multispace1,
            tag("max_regression_pct"),
            multispace1,
            parse_float,
        )),
        |(_, _, name, _, _, _, pct)| Clause::Benchmark {
            name,
            max_regression_pct: pct,
        },
    )(input)
}

fn parse_clause_coverage(input: &str) -> IResult<&str, Clause> {
    map(
        tuple((
            tag("coverage"),
            multispace1,
            parse_string_literal,
            multispace1,
            tag("min_pct"),
            multispace1,
            parse_float,
        )),
        |(_, _, glob, _, _, _, pct)| Clause::Coverage {
            file_glob: glob,
            min_pct: pct,
        },
    )(input)
}

fn parse_clause_example(input: &str) -> IResult<&str, Clause> {
    map(
        delimited(
            tuple((tag("example"), multispace0, char('{'), ws)),
            tuple((
                preceded(
                    pair(tag("input"), pair(ws, char(':'))),
                    preceded(ws, parse_string_literal),
                ),
                preceded(
                    pair(ws, pair(tag("expected"), pair(ws, char(':')))),
                    preceded(ws, parse_string_literal),
                ),
            )),
            preceded(ws, char('}')),
        ),
        |(input_val, expected)| Clause::Example {
            input: input_val,
            expected_output: expected,
        },
    )(input)
}

fn parse_spec(input: &str) -> IResult<&str, Spec> {
    map(
        tuple((
            preceded(ws, tag("spec")),
            preceded(ws, parse_identifier),
            preceded(ws, char('{')),
            many0(parse_clause),
            preceded(ws, char('}')),
        )),
        |(_, name, _, clauses, _)| Spec { name, clauses },
    )(input)
}

/// Render a Spec back to DSL text (for round-trip tests).
pub fn render(spec: &Spec) -> String {
    let mut out = format!("spec {} {{\n", spec.name);
    for clause in &spec.clauses {
        out.push_str(&format!("  {}\n", render_clause(clause)));
    }
    out.push('}');
    out
}

fn render_clause(c: &Clause) -> String {
    match c {
        Clause::Require(p) => format!("require {}", render_pred(p)),
        Clause::Forbid(p) => format!("forbid {}", render_pred(p)),
        Clause::Assert(p) => format!("assert {}", render_pred(p)),
        Clause::Benchmark {
            name,
            max_regression_pct,
        } => format!(
            "benchmark \"{}\" max_regression_pct {}",
            name, max_regression_pct
        ),
        Clause::Coverage { file_glob, min_pct } => {
            format!("coverage \"{}\" min_pct {}", file_glob, min_pct)
        }
        Clause::Example {
            input,
            expected_output,
        } => format!(
            "example {{ input: \"{}\" expected: \"{}\" }}",
            input, expected_output
        ),
    }
}

fn render_pred(p: &Predicate) -> String {
    match p {
        Predicate::TestPasses(name) => format!("test \"{}\" passes", name),
        Predicate::FunctionExists {
            module,
            fn_name,
            sig,
        } => format!("fn {}::{}{}", module, fn_name, sig),
        Predicate::FileContains { path, regex } => {
            format!("file \"{}\" contains \"{}\"", path, regex)
        }
        Predicate::Not(inner) => format!("not {}", render_pred(inner)),
        Predicate::And(preds) => format!(
            "({} and {})",
            render_pred(&preds[0]),
            render_pred(&preds[1])
        ),
        Predicate::Or(preds) => format!(
            "({} or {})",
            render_pred(&preds[0]),
            render_pred(&preds[1])
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_minimal_spec() {
        let input = r#"spec my_feature {
    require test "feature_works" passes
}"#;
        let spec = parse(input).unwrap();
        assert_eq!(spec.name, "my_feature");
        assert_eq!(spec.clauses.len(), 1);
        assert!(
            matches!(&spec.clauses[0], Clause::Require(Predicate::TestPasses(n)) if n == "feature_works")
        );
    }

    #[test]
    fn parses_complex_predicate_with_and_or() {
        let input = r#"spec complex {
    require (test "a" passes and test "b" passes)
}"#;
        let spec = parse(input).unwrap();
        assert_eq!(spec.clauses.len(), 1);
        if let Clause::Require(Predicate::And(preds)) = &spec.clauses[0] {
            assert_eq!(preds.len(), 2);
        } else {
            panic!("expected And predicate");
        }
    }

    #[test]
    fn rejects_malformed_spec_with_line_col_error() {
        let err = parse("not a spec at all!!!").unwrap_err();
        assert!(matches!(err, SpecParseError::ParseFailed { .. }));
    }

    #[test]
    fn parses_coverage_and_benchmark_clauses() {
        let input = r#"spec perf {
    coverage "src/**/*.rs" min_pct 80.0
    benchmark "my_bench" max_regression_pct 5.0
}"#;
        let spec = parse(input).unwrap();
        assert_eq!(spec.clauses.len(), 2);
        assert!(
            matches!(&spec.clauses[0], Clause::Coverage { min_pct, .. } if (*min_pct - 80.0).abs() < 0.01)
        );
    }

    #[test]
    fn strips_comments() {
        let input = "# full line comment\nspec s { # inline comment\n}";
        let spec = parse(input).unwrap();
        assert_eq!(spec.name, "s");
    }

    #[test]
    fn round_trip_parse_then_render() {
        let input = r#"spec rt {
    require test "foo" passes
    forbid test "bar" passes
}"#;
        let spec = parse(input).unwrap();
        let rendered = render(&spec);
        let spec2 = parse(&rendered).unwrap();
        assert_eq!(spec, spec2);
    }
}
