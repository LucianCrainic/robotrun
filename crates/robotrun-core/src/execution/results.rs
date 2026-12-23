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
    /// The test's start time as Robot 7 wrote it (`2026-12-06T18:48:03.123456`,
    /// local time without a zone); `None` when absent.
    pub start: Option<String>,
    /// The test's duration (`elapsed` seconds); `None` when absent or invalid.
    pub elapsed: Option<Duration>,
}
#[derive(Clone, Debug, Default)]
pub struct RunResults {
    pub tests: Vec<TestResult>,
    /// The top suite's start time as Robot wrote it; `None` when absent
    /// (rebot's merged top suite has none).
    pub start: Option<String>,
    /// The top suite's duration; `None` when absent or invalid.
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
/// Robot 7's `start` attribute, kept as written; empty means absent.
fn timing_start(e: &BytesStart<'_>) -> Option<String> {
    attr(e, "start")
        .ok()
        .flatten()
        .filter(|start| !start.trim().is_empty())
}
/// Robot 7's `elapsed` attribute (seconds); garbage, negative or overflowing
/// values are absent, never an error.
fn timing_elapsed(e: &BytesStart<'_>) -> Option<Duration> {
    let seconds: f64 = attr(e, "elapsed").ok().flatten()?.trim().parse().ok()?;
    Duration::try_from_secs_f64(seconds).ok()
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
                        let test = test.as_mut().unwrap();
                        test.status = parse_status(attr(e, "status")?.as_deref())?;
                        test.start = timing_start(e);
                        test.elapsed = timing_elapsed(e);
                        status_depth = Some(depth);
                        got_status = true;
                    }
                    // The top suite's own status (its message is not kept).
                    "status" if test.is_none() && suite_depths == [2] && depth == 3 => {
                        result.start = timing_start(e);
                        result.elapsed = timing_elapsed(e);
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
                let test = test.as_mut().unwrap();
                test.status = parse_status(attr(e, "status")?.as_deref())?;
                test.start = timing_start(e);
                test.elapsed = timing_elapsed(e);
                got_status = true;
            }
            Event::Empty(ref e)
                if e.name().as_ref() == "status"
                    && test.is_none()
                    && suite_depths == [2]
                    && depth == 2 =>
            {
                result.start = timing_start(e);
                result.elapsed = timing_elapsed(e);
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
/// A test's message as plain text to show. Results keep Robot's message as
/// it is, but `rebot --merge` replaces a rerun test's message with an HTML
/// note ("Test has been re-executed and results merged") holding the new and
/// old statuses and messages: shown, that is only the new message (empty when
/// the new result has none). Any other message is returned unchanged.
pub fn plain_message(message: &str) -> std::borrow::Cow<'_, str> {
    match merged_message(message) {
        Some(text) => std::borrow::Cow::Owned(text),
        None => std::borrow::Cow::Borrowed(message),
    }
}

/// The new message of a rebot merge note; `None` when `message` is not one.
fn merged_message(message: &str) -> Option<String> {
    let note = message.strip_prefix("*HTML* ")?;
    if !note.starts_with("<span class=\"merge\">") {
        return None;
    }
    const NEW: &str = "<span class=\"new-message\">New message:</span>";
    let Some(start) = note.find(NEW) else {
        // The new result has no message (a pass, usually).
        return Some(String::new());
    };
    let rest = &note[start + NEW.len()..];
    let end = ["<br><hr>", "<hr>"]
        .iter()
        .filter_map(|separator| rest.find(separator))
        .min()
        .unwrap_or(rest.len());
    let rest = rest[..end].strip_suffix("<br>").unwrap_or(&rest[..end]);
    // Robot escapes the message and turns URLs into links: drop the tags,
    // then the escapes.
    let mut text = String::with_capacity(rest.len());
    let mut in_tag = false;
    for c in rest.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = text.trim();
    Some(match quick_xml::escape::unescape(text) {
        Ok(text) => text.into_owned(),
        Err(_) => text.to_owned(),
    })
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
    fn robot_7_timing_is_read_from_final_statuses_and_garbage_is_absent() {
        let xml = r#"<robot schemaversion="5"><suite name="Root"><suite name="Suite"><test name="A"><kw><status status="PASS" start="2026-01-01T00:00:00.000001" elapsed="9"/></kw><status status="PASS" start="2026-12-06T18:48:03.123456" elapsed="0.042"/></test><test name="B"><status status="FAIL" start="" elapsed="soon">boom</status></test><test name="C"><status status="SKIP" elapsed="-1"/></test><test name="D"><status status="PASS"/></test><status status="FAIL" start="2026-12-06T18:48:03.000000" elapsed="5.5"/></suite><status status="FAIL" start="2026-12-06T18:48:02.900000" elapsed="6.25"/></suite></robot>"#;
        let result = parse(xml.as_bytes()).unwrap();
        let a = &result.tests[0];
        assert_eq!(a.start.as_deref(), Some("2026-12-06T18:48:03.123456"));
        assert_eq!(a.elapsed, Some(Duration::from_millis(42)));
        let b = &result.tests[1];
        assert_eq!((b.start.as_deref(), b.elapsed), (None, None));
        assert_eq!(b.message, "boom");
        assert_eq!(result.tests[2].elapsed, None, "negative");
        let d = &result.tests[3];
        assert_eq!((d.start.as_deref(), d.elapsed), (None, None));
        assert_eq!(result.start.as_deref(), Some("2026-12-06T18:48:02.900000"));
        assert_eq!(result.elapsed, Some(Duration::from_millis(6250)));
        // A top suite with a message, and rebot's merged top suite without a start.
        let xml = r#"<robot><suite name="Root"><test name="A"><status status="PASS"/></test><status status="PASS" elapsed="1.5">note</status></suite></robot>"#;
        let result = parse(xml.as_bytes()).unwrap();
        assert_eq!(result.start, None);
        assert_eq!(result.elapsed, Some(Duration::from_millis(1500)));
        assert_eq!(result.tests[0].message, "");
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
    fn keeps_the_new_message_of_results_rebot_merged() {
        let note = concat!(
            "*HTML* <span class=\"merge\">Test has been re-executed and results merged.</span>",
            "<hr><span class=\"new-status\">New status:</span> <span class=\"fail\">FAIL</span><br>",
            "<span class=\"new-message\">New message:</span> a &lt; b, see ",
            "<a href=\"http://x\">http://x</a><br><hr>",
            "<span class=\"old-status\">Old status:</span> <span class=\"fail\">FAIL</span><br>",
            "<span class=\"old-message\">Old message:</span> older<br>",
        );
        assert_eq!(merged_message(note).as_deref(), Some("a < b, see http://x"));
        let passed = concat!(
            "*HTML* <span class=\"merge\">Test has been re-executed and results merged.</span>",
            "<hr><span class=\"new-status\">New status:</span> <span class=\"pass\">PASS</span><br>",
            "<hr><span class=\"old-status\">Old status:</span> <span class=\"fail\">FAIL</span><br>",
            "<span class=\"old-message\">Old message:</span> boom<br>",
        );
        assert_eq!(merged_message(passed).as_deref(), Some(""));
        assert_eq!(merged_message("*HTML* <b>own html</b>"), None);
        assert_eq!(merged_message("plain"), None);
        assert_eq!(plain_message(note), "a < b, see http://x");
        assert_eq!(
            plain_message("*HTML* <b>own html</b>"),
            "*HTML* <b>own html</b>"
        );
    }

    #[test]
    fn preserves_literal_entity_text_and_cdata_failure_messages() {
        let xml = r#"<robot schemaversion="5"><suite name="Root"><test name="A"><status status="FAIL">Literal &amp;lt; &#x1f980; <![CDATA[<raw>]]></status></test></suite></robot>"#;
        let results = parse(xml.as_bytes()).unwrap();
        assert_eq!(results.tests[0].message, "Literal &lt; 🦀 <raw>");
    }
}
