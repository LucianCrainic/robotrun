//! Static browsing filters. Tags are literal, normalized names, never Robot CLI patterns.
mod expression;
pub use expression::{Expr, parse};

use crate::model::{Project, Test, normalize};
use anyhow::Result;

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub search: String,
    pub suite: String,
    pub directory: String,
    pub expression: String,
}

#[derive(Clone, Debug)]
pub struct CompiledFilter {
    search: String,
    suite: String,
    directory: String,
    expression: Option<Expr>,
    expression_source: String,
}

impl Default for CompiledFilter {
    fn default() -> Self {
        Filter::default().compile().expect("empty filter is valid")
    }
}

impl Filter {
    pub fn compile(&self) -> Result<CompiledFilter> {
        Ok(CompiledFilter {
            search: normalize(&self.search),
            suite: normalize(&self.suite),
            directory: self.directory.replace('\\', "/").to_lowercase(),
            expression: parse(&self.expression)?,
            expression_source: self.expression.trim().to_owned(),
        })
    }
}

impl CompiledFilter {
    /// Whether a test matches the statically discoverable non-tag fields.
    pub fn matches_names(&self, test: &Test) -> bool {
        (self.search.is_empty() || normalize(&test.name).contains(&self.search))
            && (self.suite.is_empty() || normalize(&test.suite_name).contains(&self.suite))
            && (self.directory.is_empty()
                || test.path.parent().is_some_and(|p| {
                    p.to_string_lossy()
                        .replace('\\', "/")
                        .to_lowercase()
                        .contains(&self.directory)
                }))
    }

    pub fn matches(&self, test: &Test) -> bool {
        self.matches_names(test)
            && self
                .expression
                .as_ref()
                .is_none_or(|expr| expr.matches(&test.tags))
    }

    pub fn matching(&self, project: &Project) -> Vec<usize> {
        // Manually built models may omit the discovery index (e.g. callers of
        // the library); retain the same public matching semantics for them.
        if project.tags.is_empty() {
            return project
                .tests
                .iter()
                .enumerate()
                .filter_map(|(i, test)| self.matches(test).then_some(i))
                .collect();
        }
        let tags = self
            .expression
            .as_ref()
            .map(|expr| expr.indexed_matches(project));
        project
            .tests
            .iter()
            .enumerate()
            .filter_map(|(i, test)| {
                (self.matches_names(test) && tags.as_ref().is_none_or(|tags| tags[i])).then_some(i)
            })
            .collect()
    }

    pub fn has_tag_expression(&self) -> bool {
        self.expression.is_some()
    }

    pub fn expression_source(&self) -> &str {
        &self.expression_source
    }
}
