use crate::model::{Project, normalize};
use anyhow::{Result, bail};

/// Boolean tag expression, with NOT > AND > OR precedence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    Tag(String),
    Not(Box<Self>),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
}

impl Expr {
    pub(crate) fn indexed_matches(&self, project: &Project) -> Vec<bool> {
        match self {
            Self::Tag(name) => {
                let mut matching = vec![false; project.tests.len()];
                // The discovery index retains display spelling; normalize only
                // distinct tags, rather than every tag on every test.
                for (tag, indices) in &project.tags {
                    if normalize(tag) == *name {
                        for &index in indices {
                            if let Some(value) = matching.get_mut(index) {
                                *value = true;
                            }
                        }
                    }
                }
                matching
            }
            Self::Not(expr) => expr
                .indexed_matches(project)
                .into_iter()
                .map(|value| !value)
                .collect(),
            Self::And(left, right) => left
                .indexed_matches(project)
                .into_iter()
                .zip(right.indexed_matches(project))
                .map(|(a, b)| a && b)
                .collect(),
            Self::Or(left, right) => left
                .indexed_matches(project)
                .into_iter()
                .zip(right.indexed_matches(project))
                .map(|(a, b)| a || b)
                .collect(),
        }
    }
    pub fn matches(&self, tags: &[String]) -> bool {
        match self {
            Self::Tag(name) => tags.iter().any(|tag| normalize(tag) == *name),
            Self::Not(expr) => !expr.matches(tags),
            Self::And(left, right) => left.matches(tags) && right.matches(tags),
            Self::Or(left, right) => left.matches(tags) || right.matches(tags),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Tag(String),
    And,
    Or,
    Not,
    Open,
    Close,
}

pub fn parse(input: &str) -> Result<Option<Expr>> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return Ok(None);
    }
    let mut parser = Parser {
        tokens: &tokens,
        index: 0,
    };
    let expr = parser.or(0)?;
    if parser.index != tokens.len() {
        bail!(
            "Unexpected token at position {}; use AND or OR between tags",
            parser.index + 1
        );
    }
    Ok(Some(expr))
}

fn tokenize(input: &str) -> Result<Vec<Token>> {
    let mut chars = input.chars().peekable();
    let mut tokens = Vec::new();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        tokens.push(match c {
            '(' => Token::Open,
            ')' => Token::Close,
            '\'' | '"' => {
                let mut value = String::new();
                let mut closed = false;
                while let Some(next) = chars.next() {
                    if next == c {
                        closed = true;
                        break;
                    }
                    if next == '\\' {
                        let escaped = chars
                            .next()
                            .ok_or_else(|| anyhow::anyhow!("Unfinished escape in quoted tag"))?;
                        value.push(escaped);
                    } else {
                        value.push(next);
                    }
                }
                if !closed {
                    bail!("Unclosed quoted tag");
                }
                if normalize(&value).is_empty() {
                    bail!("Tag names cannot be empty");
                }
                Token::Tag(normalize(&value))
            }
            _ => {
                let mut word = String::from(c);
                while let Some(&next) = chars.peek() {
                    if next.is_whitespace() || next == '(' || next == ')' {
                        break;
                    }
                    word.push(chars.next().expect("peeked character"));
                }
                match word.to_ascii_uppercase().as_str() {
                    "AND" => Token::And,
                    "OR" => Token::Or,
                    "NOT" => Token::Not,
                    _ => {
                        let tag = normalize(&word);
                        if tag.is_empty() {
                            bail!("Tag names cannot be empty after normalization");
                        }
                        Token::Tag(tag)
                    }
                }
            }
        });
        if tokens.len() > 1024 {
            bail!("Tag expression is too large (maximum 1024 tokens)");
        }
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    index: usize,
}

impl Parser<'_> {
    fn or(&mut self, depth: usize) -> Result<Expr> {
        let mut left = self.and(depth)?;
        while self.take(&Token::Or) {
            left = Expr::Or(Box::new(left), Box::new(self.and(depth)?));
        }
        Ok(left)
    }
    fn and(&mut self, depth: usize) -> Result<Expr> {
        let mut left = self.unary(depth)?;
        while self.take(&Token::And) {
            left = Expr::And(Box::new(left), Box::new(self.unary(depth)?));
        }
        Ok(left)
    }
    fn unary(&mut self, depth: usize) -> Result<Expr> {
        if depth > 64 {
            bail!("Tag expression nesting exceeds 64 levels");
        }
        if self.take(&Token::Not) {
            return Ok(Expr::Not(Box::new(self.unary(depth + 1)?)));
        }
        if self.take(&Token::Open) {
            let expr = self.or(depth + 1)?;
            if !self.take(&Token::Close) {
                bail!("Missing closing parenthesis");
            }
            return Ok(expr);
        }
        if let Some(Token::Tag(name)) = self.tokens.get(self.index) {
            self.index += 1;
            return Ok(Expr::Tag(name.clone()));
        }
        bail!("Expected a tag, NOT or '(' at token {}", self.index + 1)
    }
    fn take(&mut self, expected: &Token) -> bool {
        if self.tokens.get(self.index) == Some(expected) {
            self.index += 1;
            true
        } else {
            false
        }
    }
}
