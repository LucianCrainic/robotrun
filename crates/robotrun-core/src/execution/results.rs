//! Read Robot Framework 7.x output without importing or modifying its artifacts.
use anyhow::{Context, Result, bail};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::{io::BufRead, path::PathBuf, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pass,
    Fail,
    Skip,
}
#[derive(Clone, Debug)]
pub struct TestResult {
    pub name: String,
    pub long_name: String,
    pub source: Option<PathBuf>,
    pub line: Option<usize>,
    pub status: Status,
    pub message: String,
    /// The test's start time as Robot wrote it (not parsed yet: always `None`).
    pub start: Option<String>,
    /// The test's duration (not parsed yet: always `None`).
    pub elapsed: Option<Duration>,
}
#[derive(Clone, Debug, Default)]
pub struct RunResults {
    pub tests: Vec<TestResult>,
    /// The top suite's start time as Robot wrote it (not parsed yet: always `None`).
    pub start: Option<String>,
    /// The top suite's duration (not parsed yet: always `None`).
    pub elapsed: Option<Duration>,
}
impl RunResults {
    pub fn passed(&self) -> usize {
        self.tests
            .iter()
            .filter(|t| t.status == Status::Pass)
            .count()
    }
    pub fn failed(&self) -> usize {
        self.tests
            .iter()
            .filter(|t| t.status == Status::Fail)
            .count()
    }
    pub fn skipped(&self) -> usize {
        self.tests
            .iter()
            .filter(|t| t.status == Status::Skip)
            .count()
    }
    pub fn total(&self) -> usize {
        self.tests.len()
    }
}
fn attr(e: &BytesStart<'_>, key: &str) -> Result<Option<String>> {
    for attr in e.attributes() {
        let attr = attr?;
        if attr.key.as_ref() == key {
            return Ok(Some(
                attr.normalized_value(quick_xml::XmlVersion::Implicit1_0)?
                    .into_owned(),
            ));
        }
    }
    Ok(None)
}
pub fn parse_file(path: &std::path::Path) -> Result<RunResults> {
    parse(std::io::BufReader::new(
        std::fs::File::open(path).with_context(|| format!("Cannot read {}", path.display()))?,
    ))
}
pub fn parse(input: impl BufRead) -> Result<RunResults> {
    let mut reader = Reader::from_reader(input);
    reader.config_mut().trim_text(false);
    let mut buffer = Vec::new();
    let mut suites: Vec<(String, Option<PathBuf>)> = Vec::new();
    let mut suite_depths = Vec::new();
    let mut result = RunResults::default();
    let mut test: Option<TestResult> = None;
    let mut depth = 0usize;
    let mut test_depth = 0usize;
    let mut status_depth = None;
    let mut got_status = false;
    let mut saw_robot = false;
    let mut closed_robot = false;
    loop {
        match reader.read_event_into(&mut buffer)? {
            Event::Start(ref e) => {
                depth += 1;
                if depth == 1 && (e.name().as_ref() != "robot" || saw_robot) {
                    bail!("output.xml must contain a single Robot Framework root element");
                }
                match e.name().as_ref() {
                    "robot" => {
                        if depth != 1 {
                            bail!("Nested Robot Framework root element");
                        }
                        if let Some(schema) = attr(e, "schemaversion")?
                            && !matches!(schema.as_str(), "4" | "5")
                        {
                            bail!(
                                "Unsupported Robot Framework output schema {schema}; supported schemas are 4 and 5"
                            );
                        }
                        saw_robot = true;
                    }
                    "suite" if depth == 2 || !suites.is_empty() => {
                        if test.is_some() || suite_depths.last().copied().unwrap_or(1) + 1 != depth
                        {
                            bail!("Suite result is outside the Robot suite hierarchy");
                        }
                        suite_depths.push(depth);
                        suites.push((
                            attr(e, "name")?.unwrap_or_default(),
                            attr(e, "source")?.map(PathBuf::from),
                        ));
                    }
                    "test" => {
                        if suite_depths.last().copied() != Some(depth - 1) {
                            bail!("Test result is outside a suite");
                        }
                        if test.is_some() {
                            bail!("Nested test elements in output.xml");
                        }
                        let name = attr(e, "name")?.context("Test result has no name")?;
                        let mut names: Vec<&str> =
                            suites.iter().map(|(name, _)| name.as_str()).collect();
                        names.push(&name);
                        test = Some(TestResult {
                            long_name: names.join("."),
                            name,
                            source: attr(e, "source")?
                                .map(PathBuf::from)
                                .or_else(|| suites.last().and_then(|(_, p)| p.clone())),
                            line: attr(e, "line")?.and_then(|s| s.parse().ok()),
                            status: Status::Fail,
                            message: String::new(),
                            start: None,
                            elapsed: None,
                        });
                        test_depth = depth;
                        got_status = false;
                    }
                    "status" if test.is_some() && depth == test_depth + 1 => {
                        if got_status {
                            bail!("Test result has multiple final statuses");
                        }
                        test.as_mut().unwrap().status =
                            parse_status(attr(e, "status")?.as_deref())?;
                        status_depth = Some(depth);
                        got_status = true;
                    }
                    _ => {}
                }
            }
            Event::Empty(_) if depth == 0 => {
                bail!("Unexpected element outside Robot Framework root element");
            }
            Event::Empty(ref e) if e.name().as_ref() == "robot" => {
                bail!("Nested Robot Framework root element");
            }
            Event::Empty(ref e)
                if e.name().as_ref() == "status" && test.is_some() && depth == test_depth =>
            {
                if got_status {
                    bail!("Test result has multiple final statuses");
                }
                test.as_mut().unwrap().status = parse_status(attr(e, "status")?.as_deref())?;
                got_status = true;
            }
            Event::Empty(ref e) if e.name().as_ref() == "test" => {
                bail!("Test result has no final status");
            }
            Event::Text(ref e) if depth == 0 && !e.xml10_content().trim().is_empty() => {
                bail!("Unexpected content outside Robot Framework root element");
            }
            Event::Text(ref e) if status_depth.is_some() => {
                let text = e.xml10_content();
                test.as_mut()
                    .unwrap()
                    .message
                    .push_str(&quick_xml::escape::unescape(&text)?);
            }
            Event::CData(ref e) if status_depth.is_some() => {
                test.as_mut().unwrap().message.push_str(&e.xml10_content());
            }
            Event::GeneralRef(ref e) if status_depth.is_some() => {
                let reference = e.xml10_content();
                let escaped = format!("&{reference};");
                test.as_mut()
                    .unwrap()
                    .message
                    .push_str(&quick_xml::escape::unescape(&escaped)?);
            }
            Event::End(ref e) => {
                match e.name().as_ref() {
                    "status" if status_depth == Some(depth) => {
                        status_depth = None;
                    }
                    "test" => {
                        if !got_status {
                            bail!("Test result has no final status");
                        }
                        result
                            .tests
                            .push(test.take().context("Unmatched test result")?);
                    }
                    "suite" if suite_depths.last().copied() == Some(depth) => {
                        suites.pop();
                        suite_depths.pop();
                    }
                    "robot" => {
                        closed_robot = true;
                    }
                    _ => {}
                }
                depth = depth.saturating_sub(1);
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }
    if !saw_robot || !closed_robot || depth != 0 || test.is_some() || !suites.is_empty() {
        bail!("Incomplete or invalid Robot Framework output.xml");
    }
    Ok(result)
}
fn parse_status(status: Option<&str>) -> Result<Status> {
    match status {
        Some("PASS") => Ok(Status::Pass),
        Some("FAIL") => Ok(Status::Fail),
        Some("SKIP") => Ok(Status::Skip),
        _ => bail!("Unsupported test status {status:?}"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn final_status_ignores_nested_keyword_status_and_statistics() {
        let xml = r#"<robot><suite name="Root"><suite name="Suite" source="/tmp/a b.robot"><test name="A &amp; B" line="8"><kw><status status="FAIL">inner</status></kw><status status="PASS"/></test><test name="Bad"><status status="FAIL">A &lt; B &amp; C</status></test><test name="Skip"><status status="SKIP">reason</status></test><status status="FAIL"/></suite></suite><statistics><suite><stat pass="1" fail="0">Root.Suite</stat></suite></statistics></robot>"#;
        let result = parse(xml.as_bytes()).unwrap();
        assert_eq!(
            (result.passed(), result.failed(), result.skipped()),
            (1, 1, 1)
        );
        assert_eq!(result.tests[0].long_name, "Root.Suite.A & B");
        assert_eq!(
            result.tests[0].source.as_ref().unwrap(),
            &PathBuf::from("/tmp/a b.robot")
        );
        assert_eq!(result.tests[1].message, "A < B & C");
    }
    #[test]
    fn rejects_truncated_and_missing_status() {
        assert!(parse(b"<robot><suite>".as_slice()).is_err());
        assert!(parse(b"<robot><test name='A'></test></robot>".as_slice()).is_err());
    }
    #[test]
    fn rejects_invalid_result_hierarchies_and_ambiguous_statuses() {
        for xml in [
            "<other><robot></robot></other>",
            "<robot></robot><robot></robot>",
            "<robot></robot><other/>",
            "<robot><test name='A'><status status='PASS'/></test></robot>",
            "<robot><suite><test name='A'><status status='PASS'/><status status='FAIL'/></test></suite></robot>",
            "<robot><suite><test name='A'><status status='PASS'></status><status status='FAIL'/></test></suite></robot>",
            "<robot><suite><test name='A'/></suite></robot>",
            "<robot schemaversion='999'></robot>",
        ] {
            assert!(parse(xml.as_bytes()).is_err(), "{xml}");
        }
    }

    #[test]
    fn preserves_literal_entity_text_and_cdata_failure_messages() {
        let xml = r#"<robot schemaversion="5"><suite name="Root"><test name="A"><status status="FAIL">Literal &amp;lt; &#x1f980; <![CDATA[<raw>]]></status></test></suite></robot>"#;
        let results = parse(xml.as_bytes()).unwrap();
        assert_eq!(results.tests[0].message, "Literal &lt; 🦀 <raw>");
    }
}
