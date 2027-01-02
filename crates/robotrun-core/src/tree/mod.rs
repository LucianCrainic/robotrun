//! Presentation-neutral test tree: nodes, expansion, visible rows and rails.
use crate::model::Project;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    time::SystemTime,
};

mod sort;
pub use sort::{SortBy, TreeSort, natural_cmp};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeKind {
    #[default]
    Directory,
    Suite,
    Test,
}
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub key: String,
    pub label: String,
    pub depth: usize,
    pub kind: NodeKind,
    /// Every test below the node, including ones the filter hides.
    pub tests: Vec<usize>,
    /// Byte length of a leading test-case code in `label`, e.g. `T01-TC02`; 0 when none.
    pub code_end: usize,
    /// Where the readable title starts in `label`.
    pub title_start: usize,
    /// Leading bytes of the code repeated from the parent's code, e.g. `T01-`.
    pub code_shared: usize,
    /// Width of the widest code among siblings, so titles line up in a column.
    pub code_column: usize,
}

/// A project's explorer tree and the rows the current filter and expansion show.
#[derive(Clone, Debug)]
pub struct TestTree {
    nodes: Vec<Node>,
    /// Keys of expanded nodes; may hold keys that no longer exist.
    expanded: HashSet<String>,
    /// Per project test: whether it matched the filter of the last rebuild.
    matching: Vec<bool>,
    visible: Vec<usize>,
    rails: Vec<u128>,
    generation: u64,
    sort: TreeSort,
}

impl TestTree {
    /// A tree with every group expanded, in the default order.
    pub fn new(project: &Project, matching: &[usize]) -> Self {
        Self::sorted(project, matching, TreeSort::default())
    }
    /// A tree with every group expanded, in `sort`'s order.
    pub fn sorted(project: &Project, matching: &[usize], sort: TreeSort) -> Self {
        let nodes = build_nodes(project, sort);
        let mut tree = Self {
            expanded: HashSet::new(),
            nodes,
            matching: vec![],
            visible: vec![],
            rails: vec![],
            generation: 0,
            sort,
        };
        tree.expanded = tree.group_keys();
        tree.rebuild(project.tests.len(), matching);
        tree
    }
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }
    /// Node indices, one per visible row.
    pub fn visible(&self) -> &[usize] {
        &self.visible
    }
    /// Tree rails per visible row: bit `d` is set when the row (at `d` equal to
    /// its depth) or its ancestor at depth `d` has a later visible sibling.
    pub fn rails(&self) -> &[u128] {
        &self.rails
    }
    pub fn expanded(&self) -> &HashSet<String> {
        &self.expanded
    }
    pub fn row(&self, row: usize) -> Option<&Node> {
        self.visible.get(row).map(|&i| &self.nodes[i])
    }
    pub fn row_of(&self, key: &str) -> Option<usize> {
        self.visible.iter().position(|&i| self.nodes[i].key == key)
    }
    /// The nearest row above `row` with a smaller depth (`h`/Left on a leaf).
    pub fn parent_row(&self, row: usize) -> Option<usize> {
        let depth = self.row(row)?.depth;
        self.visible[..row]
            .iter()
            .rposition(|&i| self.nodes[i].depth < depth)
    }
    /// The depth-0 row at or above `row` (clamped to the last row); it stays
    /// visible when everything collapses.
    pub fn root_row(&self, row: usize) -> Option<usize> {
        let last = self.visible.len().checked_sub(1)?;
        self.visible[..=row.min(last)]
            .iter()
            .rposition(|&i| self.nodes[i].depth == 0)
    }
    /// The row to focus after a rebuild: the same key if still visible, else
    /// the previous row, clamped to the rows that exist.
    pub fn refocus(&self, previous_key: Option<&str>, previous_row: usize) -> usize {
        previous_key
            .and_then(|key| self.row_of(key))
            .unwrap_or(previous_row)
            .min(self.visible.len().saturating_sub(1))
    }
    /// Changes whenever the visible rows are rebuilt.
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn sort(&self) -> TreeSort {
        self.sort
    }

    /// Any node by key, visible or not.
    pub(crate) fn find(&self, key: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.key == key)
    }
    /// Rebuild the rows for a new set of matching tests.
    pub(crate) fn rebuild(&mut self, test_count: usize, matching: &[usize]) {
        self.matching.clear();
        self.matching.resize(test_count, false);
        for &i in matching {
            self.matching[i] = true;
        }
        self.rebuild_rows();
    }
    /// New nodes for a rediscovered project; `expanded` is kept as-is.
    pub(crate) fn replace_project(&mut self, project: &Project, matching: &[usize]) {
        self.nodes = build_nodes(project, self.sort);
        self.rebuild(project.tests.len(), matching);
    }
    /// Reorder the nodes; expansion (by key) and the filter's rows are kept.
    /// Returns whether anything changed: the same sort rebuilds nothing.
    pub(crate) fn set_sort(&mut self, project: &Project, sort: TreeSort) -> bool {
        if sort == self.sort {
            return false;
        }
        self.sort = sort;
        self.nodes = build_nodes(project, sort);
        self.rebuild_rows();
        true
    }
    /// Unknown keys are ignored.
    pub(crate) fn set_expanded(&mut self, key: &str, expanded: bool) {
        if self.find(key).is_none() {
            return;
        }
        let changed = if expanded {
            self.expanded.insert(key.to_owned())
        } else {
            self.expanded.remove(key)
        };
        if changed {
            self.rebuild_rows();
        }
    }
    pub(crate) fn toggle_expanded(&mut self, key: &str) {
        let expanded = !self.expanded.contains(key);
        self.set_expanded(key, expanded);
    }
    pub(crate) fn expand_all(&mut self) {
        let groups = self.group_keys();
        if groups != self.expanded {
            self.expanded = groups;
            self.rebuild_rows();
        }
    }
    pub(crate) fn collapse_all(&mut self) {
        if !self.expanded.is_empty() {
            self.expanded.clear();
            self.rebuild_rows();
        }
    }

    fn group_keys(&self) -> HashSet<String> {
        self.nodes
            .iter()
            .filter(|n| n.kind != NodeKind::Test)
            .map(|n| n.key.clone())
            .collect()
    }
    fn rebuild_rows(&mut self) {
        self.visible.clear();
        let mut collapsed_depth = None;
        for (i, node) in self.nodes.iter().enumerate() {
            if let Some(depth) = collapsed_depth {
                if node.depth > depth {
                    continue;
                }
                collapsed_depth = None;
            }
            if !node.tests.iter().any(|&t| self.matching[t]) {
                continue;
            }
            self.visible.push(i);
            if node.kind != NodeKind::Test && !self.expanded.contains(&node.key) {
                collapsed_depth = Some(node.depth);
            }
        }
        // Walk upwards: a row has a later sibling while a row of the same depth
        // follows it before any shallower row closes its parent.
        self.rails.clear();
        self.rails.resize(self.visible.len(), 0);
        let mut open: u128 = 0;
        for row in (0..self.visible.len()).rev() {
            let depth = self.nodes[self.visible[row]].depth.min(126);
            let bit = 1u128 << depth;
            open &= (bit << 1) - 1;
            self.rails[row] = open;
            open |= bit;
        }
        self.generation = self.generation.wrapping_add(1);
    }
}

#[derive(Default)]
struct Branch {
    directories: BTreeMap<String, Branch>,
    suites: Vec<usize>,
    /// The newest modification time of a suite file at or below this branch.
    modified: Option<SystemTime>,
}
fn build_nodes(project: &Project, sort: TreeSort) -> Vec<Node> {
    let root_dir = if project.root.is_file() {
        project.root.parent().unwrap_or(Path::new("."))
    } else {
        &project.root
    };
    // Modification times come from the discovery snapshot: sorting reads no file.
    let modified: HashMap<&Path, SystemTime> = (project.source_stamps.iter())
        .filter_map(|(path, modified, _)| Some((path.as_path(), (*modified)?)))
        .collect();
    let mut branch = Branch::default();
    for (i, suite) in project.suites.iter().enumerate() {
        let relative = suite.path.strip_prefix(root_dir).unwrap_or(&suite.path);
        let time = modified.get(suite.path.as_path()).copied();
        let mut at = &mut branch;
        at.modified = at.modified.max(time);
        if let Some(parent) = relative.parent() {
            for component in parent.components() {
                at = at
                    .directories
                    .entry(component.as_os_str().to_string_lossy().to_string())
                    .or_default();
                at.modified = at.modified.max(time);
            }
        }
        at.suites.push(i);
    }
    /// A directory (by name) or a suite (by index), in sibling order.
    enum Child<'a> {
        Directory(&'a str, &'a Branch),
        Suite(usize),
    }
    fn flatten(
        branch: &Branch,
        path: &Path,
        depth: usize,
        project: &Project,
        context: (&HashMap<&Path, SystemTime>, TreeSort),
        out: &mut Vec<Node>,
    ) -> Vec<usize> {
        let (modified, sort) = context;
        let file_name = |i: usize| {
            let path = &project.suites[i].path;
            (path.file_name()).map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy())
        };
        let mut children: Vec<(sort::Entry<'_>, Child<'_>)> = vec![];
        let names: Vec<_> = branch.suites.iter().map(|&i| file_name(i)).collect();
        for (name, child) in &branch.directories {
            let entry = sort::Entry {
                name,
                directory: true,
                modified: child.modified,
            };
            children.push((entry, Child::Directory(name, child)));
        }
        for (&i, name) in branch.suites.iter().zip(&names) {
            let entry = sort::Entry {
                name,
                directory: false,
                modified: modified.get(project.suites[i].path.as_path()).copied(),
            };
            children.push((entry, Child::Suite(i)));
        }
        // Same names (two suites from one file cannot happen; links can) keep
        // the path order of earlier versions.
        children.sort_by(|(a, a_child), (b, b_child)| {
            sort.compare(a, b).then_with(|| match (a_child, b_child) {
                (Child::Suite(x), Child::Suite(y)) => {
                    project.suites[*x].path.cmp(&project.suites[*y].path)
                }
                _ => std::cmp::Ordering::Equal,
            })
        });
        let mut descendants = vec![];
        for (_, child) in children {
            match child {
                Child::Directory(name, child) => {
                    let child_path = path.join(name);
                    let index = out.len();
                    out.push(Node {
                        key: format!("dir:{}", child_path.display()),
                        label: format!("{name}/"),
                        depth,
                        kind: NodeKind::Directory,
                        ..Node::default()
                    });
                    let tests = flatten(child, &child_path, depth + 1, project, context, out);
                    descendants.extend(&tests);
                    out[index].tests = tests;
                }
                Child::Suite(i) => {
                    let suite = &project.suites[i];
                    // Robot's own suite name (`T01 Authentication`), not the file name.
                    out.push(Node {
                        key: format!("suite:{}", suite.path.display()),
                        label: suite.name.clone(),
                        depth,
                        kind: NodeKind::Suite,
                        tests: suite.tests.clone(),
                        ..Node::default()
                    });
                    descendants.extend(&suite.tests);
                    // Tests keep their source order: Robot's execution order.
                    for &test_index in &suite.tests {
                        let test = &project.tests[test_index];
                        out.push(Node {
                            key: test.id.clone(),
                            label: test.name.clone(),
                            depth: depth + 1,
                            kind: NodeKind::Test,
                            tests: vec![test_index],
                            ..Node::default()
                        });
                    }
                }
            }
        }
        descendants
    }
    let mut nodes = vec![];
    flatten(&branch, root_dir, 0, project, (&modified, sort), &mut nodes);
    annotate_codes(&mut nodes);
    nodes
}

/// Split test-case codes from titles, find the part each code repeats from
/// its parent (`T01-` under `T01`), and size one code column per sibling group.
fn annotate_codes(nodes: &mut [Node]) {
    let mut parents = vec![None; nodes.len()];
    let mut stack: Vec<usize> = vec![];
    for i in 0..nodes.len() {
        if let Some((end, start)) = crate::model::split_code(&nodes[i].label) {
            nodes[i].code_end = end;
            nodes[i].title_start = start;
        }
        while stack
            .last()
            .is_some_and(|&p| nodes[p].depth >= nodes[i].depth)
        {
            stack.pop();
        }
        parents[i] = stack.last().copied();
        if let Some(p) = parents[i] {
            let parent = &nodes[p].label[..nodes[p].code_end];
            let code = &nodes[i].label[..nodes[i].code_end];
            if !parent.is_empty()
                && code.len() > parent.len() + 1
                && code.starts_with(parent)
                && b"-_.".contains(&code.as_bytes()[parent.len()])
            {
                nodes[i].code_shared = parent.len() + 1;
            }
        }
        stack.push(i);
    }
    let mut widest: HashMap<Option<usize>, usize> = HashMap::new();
    for (node, parent) in nodes.iter().zip(&parents) {
        let width = widest.entry(*parent).or_default();
        *width = (*width).max(node.code_end);
    }
    for (node, parent) in nodes.iter_mut().zip(&parents) {
        node.code_column = widest[parent];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Suite, Test};
    use std::path::PathBuf;

    /// Rows: T01, three tests, T02, two tests.
    fn families() -> Project {
        let mut project = Project {
            root: PathBuf::from("/project"),
            ..Project::default()
        };
        for (suite, names) in [
            (
                "T01 Login",
                &["T01-TC01 Valid", "T01-TC02 Invalid", "T01-TC10 Locked"][..],
            ),
            ("T02 Data", &["T02-TC01 Fields", "Untracked case"][..]),
        ] {
            let path = PathBuf::from(format!("/project/{}.robot", &suite[..3]));
            let first = project.tests.len();
            for name in names {
                project.tests.push(Test {
                    id: format!("{suite}/{name}"),
                    name: (*name).into(),
                    suite_name: format!("Project.{suite}"),
                    path: path.clone(),
                    ..Test::default()
                });
            }
            project.suites.push(Suite {
                name: suite.into(),
                long_name: format!("Project.{suite}"),
                path,
                tests: (first..project.tests.len()).collect(),
            });
        }
        project
    }
    /// Rows: sub/, Suite, three tests.
    fn nested() -> Project {
        let mut project = Project {
            root: PathBuf::from("/project"),
            ..Project::default()
        };
        project.tests = (0..3)
            .map(|i| Test {
                id: format!("id{i}"),
                name: format!("Test {i}"),
                suite_name: "Project.Suite".into(),
                path: PathBuf::from("/project/sub/suite.robot"),
                ..Test::default()
            })
            .collect();
        project.suites.push(Suite {
            name: "Suite".into(),
            long_name: "Project.Suite".into(),
            path: PathBuf::from("/project/sub/suite.robot"),
            tests: vec![0, 1, 2],
        });
        project
    }
    fn tree(project: &Project) -> TestTree {
        TestTree::new(project, &(0..project.tests.len()).collect::<Vec<_>>())
    }
    fn labels(tree: &TestTree) -> Vec<&str> {
        (0..tree.visible().len())
            .map(|row| tree.row(row).unwrap().label.as_str())
            .collect()
    }

    #[test]
    fn family_codes_share_a_column_and_rails_close_each_group() {
        let tree = tree(&families());
        let nodes = tree.nodes();
        let labels: Vec<_> = nodes.iter().map(|n| n.label.as_str()).collect();
        assert_eq!(labels[0], "T01 Login", "suites use Robot names, not files");
        let valid = &nodes[1];
        assert_eq!(&valid.label[..valid.code_end], "T01-TC01");
        assert_eq!(&valid.label[valid.title_start..], "Valid");
        assert_eq!(&valid.label[..valid.code_shared], "T01-");
        assert_eq!(valid.code_column, 8);
        let untracked = nodes.iter().find(|n| n.label == "Untracked case").unwrap();
        assert_eq!((untracked.code_end, untracked.code_column), (0, 8));
        assert_eq!(nodes[0].code_column, 3, "suites align among suites");
        // Rows: T01, three tests, T02, two tests.
        let has_next_sibling: Vec<_> = (0..tree.visible().len())
            .map(|row| {
                let depth = tree.row(row).unwrap().depth;
                tree.rails()[row] & (1 << depth) != 0
            })
            .collect();
        assert_eq!(
            has_next_sibling,
            [true, true, true, false, false, true, false]
        );
    }

    #[test]
    fn new_expands_every_group_and_directories_collect_their_tests() {
        let tree = tree(&nested());
        assert_eq!(
            labels(&tree),
            ["sub/", "Suite", "Test 0", "Test 1", "Test 2"]
        );
        assert_eq!(
            tree.expanded(),
            &HashSet::from([
                format!("dir:{}", Path::new("/project").join("sub").display()),
                "suite:/project/sub/suite.robot".to_owned()
            ])
        );
        let kinds: Vec<_> = tree.nodes().iter().map(|n| n.kind).collect();
        assert_eq!(
            kinds,
            [
                NodeKind::Directory,
                NodeKind::Suite,
                NodeKind::Test,
                NodeKind::Test,
                NodeKind::Test
            ]
        );
        assert_eq!(tree.nodes()[0].tests, [0, 1, 2]);
        assert_eq!(tree.nodes()[3].tests, [1]);
        assert_eq!(tree.nodes()[3].key, "id1");
        assert_eq!(tree.nodes()[3].depth, 2);
    }

    #[test]
    fn row_and_row_of_address_visible_rows_only() {
        let mut tree = tree(&families());
        assert_eq!(tree.row(4).unwrap().label, "T02 Data");
        assert_eq!(tree.row_of("T02 Data/Untracked case"), Some(6));
        assert!(tree.row(7).is_none());
        tree.set_expanded("suite:/project/T01.robot", false);
        assert_eq!(tree.row_of("T01 Login/T01-TC02 Invalid"), None);
        assert_eq!(tree.row_of("T02 Data/Untracked case"), Some(3));
        assert!(tree.find("T01 Login/T01-TC02 Invalid").is_some());
        assert!(tree.find("missing").is_none());
    }

    #[test]
    fn rows_follow_the_matching_tests() {
        let project = nested();
        let mut tree = TestTree::new(&project, &[1]);
        assert_eq!(labels(&tree), ["sub/", "Suite", "Test 1"]);
        tree.rebuild(project.tests.len(), &[]);
        assert!(tree.visible().is_empty() && tree.rails().is_empty());
        tree.rebuild(project.tests.len(), &[0, 2]);
        assert_eq!(labels(&tree), ["sub/", "Suite", "Test 0", "Test 2"]);
    }

    #[test]
    fn refocus_keeps_a_visible_key_else_clamps_the_previous_row() {
        let mut tree = tree(&families());
        let key = "T02 Data/T02-TC01 Fields";
        assert_eq!(tree.refocus(Some(key), 0), 5);
        tree.set_expanded("suite:/project/T02.robot", false);
        assert_eq!(tree.refocus(Some(key), 5), 4, "hidden key: row clamped");
        assert_eq!(tree.refocus(Some(key), 2), 2, "hidden key: same row");
        assert_eq!(tree.refocus(None, 99), 4);
        assert_eq!(tree.refocus(Some("missing"), 1), 1);
        tree.rebuild(5, &[]);
        assert_eq!(tree.refocus(Some(key), 3), 0, "no rows: 0");
    }

    #[test]
    fn parent_row_is_the_nearest_shallower_row_above() {
        let tree = tree(&nested());
        assert_eq!(tree.parent_row(4), Some(1));
        assert_eq!(tree.parent_row(1), Some(0));
        assert_eq!(tree.parent_row(0), None, "a root has no parent row");
        assert_eq!(tree.parent_row(5), None, "past the last row");
    }

    #[test]
    fn root_row_is_the_depth_zero_row_at_or_above_the_clamped_row() {
        let mut tree = tree(&families());
        assert_eq!(tree.root_row(6), Some(4));
        assert_eq!(tree.root_row(4), Some(4));
        assert_eq!(tree.root_row(3), Some(0));
        assert_eq!(tree.root_row(99), Some(4), "clamped to the last row");
        tree.rebuild(5, &[]);
        assert_eq!(tree.root_row(0), None, "no rows");
    }

    #[test]
    fn generation_changes_only_when_rows_are_rebuilt() {
        let project = families();
        let mut tree = tree(&project);
        let mut generation = tree.generation();
        let mut bumped = |tree: &TestTree| {
            let changed = tree.generation() != generation;
            generation = tree.generation();
            changed
        };
        tree.set_expanded("suite:/project/T01.robot", true);
        assert!(!bumped(&tree), "already expanded");
        tree.set_expanded("missing", false);
        assert!(!bumped(&tree), "unknown key");
        tree.toggle_expanded("suite:/project/T01.robot");
        assert!(bumped(&tree));
        assert_eq!(tree.visible().len(), 4);
        tree.toggle_expanded("suite:/project/T01.robot");
        assert!(bumped(&tree));
        assert_eq!(tree.visible().len(), 7);
        tree.expand_all();
        assert!(!bumped(&tree), "every group is already expanded");
        tree.collapse_all();
        assert!(bumped(&tree));
        assert_eq!(labels(&tree), ["T01 Login", "T02 Data"]);
        tree.collapse_all();
        assert!(!bumped(&tree));
        tree.expand_all();
        assert!(bumped(&tree));
        assert_eq!(tree.visible().len(), 7);
        tree.rebuild(project.tests.len(), &[0]);
        assert!(bumped(&tree), "a filter rebuild always bumps");
        tree.replace_project(&project, &[0]);
        assert!(bumped(&tree));
    }

    #[test]
    fn expanding_a_test_key_is_kept_like_any_other_key() {
        // `l` on a test inserts its key; it changes no rows and `+` drops it.
        let mut tree = tree(&nested());
        tree.set_expanded("id0", true);
        assert!(tree.expanded().contains("id0"));
        assert_eq!(tree.visible().len(), 5);
        tree.expand_all();
        assert!(!tree.expanded().contains("id0"));
    }

    /// Suites `T1`, `T10`, `T2` at the root, `b/T20`, `a/T123` and a lone
    /// `Zeta` file, with modification times in the order `T2`, `T10`, `T1`,
    /// `b/T20`, `Zeta`, `a/T123` (oldest first).
    fn sortable() -> Project {
        use std::time::{Duration, UNIX_EPOCH};
        let mut project = Project {
            root: PathBuf::from("/p"),
            ..Project::default()
        };
        let files = [
            ("/p/T1.robot", "T1", 30),
            ("/p/T10.robot", "T10", 20),
            ("/p/T2.robot", "T2", 10),
            ("/p/b/T20.robot", "T20", 40),
            ("/p/a/T123.robot", "T123", 60),
            ("/p/zeta.robot", "Zeta", 50),
        ];
        for (path, name, secs) in files {
            let path = PathBuf::from(path);
            let index = project.tests.len();
            project.tests.push(Test {
                id: format!("{name}/case"),
                name: "case".into(),
                suite_name: format!("P.{name}"),
                path: path.clone(),
                ..Test::default()
            });
            project.suites.push(Suite {
                name: name.into(),
                long_name: format!("P.{name}"),
                path: path.clone(),
                tests: vec![index],
            });
            let time = UNIX_EPOCH + Duration::from_secs(secs);
            project.source_stamps.push((path, Some(time), 1));
        }
        project
    }
    fn groups(tree: &TestTree) -> Vec<&str> {
        (tree.nodes().iter())
            .filter(|node| node.kind != NodeKind::Test)
            .map(|node| node.label.as_str())
            .collect()
    }

    #[test]
    fn the_default_order_is_the_order_of_earlier_versions() {
        let project = sortable();
        let tree = tree(&project);
        assert_eq!(tree.sort(), TreeSort::default());
        assert_eq!(
            groups(&tree),
            ["a/", "T123", "b/", "T20", "T1", "T10", "T2", "Zeta"],
            "directories first, then files by path, all by character code"
        );
    }

    #[test]
    fn every_strategy_orders_every_level() {
        let project = sortable();
        let all: Vec<usize> = (0..project.tests.len()).collect();
        let with = |by, descending, directories_first| {
            let sort = TreeSort {
                by,
                descending,
                directories_first,
            };
            let tree = TestTree::sorted(&project, &all, sort);
            groups(&tree)
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            with(SortBy::Natural, false, true),
            ["a/", "T123", "b/", "T20", "T1", "T2", "T10", "Zeta"]
        );
        assert_eq!(
            with(SortBy::Natural, true, true),
            ["b/", "T20", "a/", "T123", "Zeta", "T10", "T2", "T1"]
        );
        assert_eq!(
            with(SortBy::Natural, false, false),
            ["a/", "T123", "b/", "T20", "T1", "T2", "T10", "Zeta"],
            "file names compare with directory names: a, b, T1… (case-insensitive)"
        );
        assert_eq!(
            with(SortBy::Modified, true, false),
            ["a/", "T123", "Zeta", "b/", "T20", "T1", "T10", "T2"],
            "newest first; a directory is as new as its newest suite"
        );
        assert_eq!(
            with(SortBy::Modified, false, true),
            ["b/", "T20", "a/", "T123", "T2", "T10", "T1", "Zeta"]
        );
        assert_eq!(
            with(SortBy::Lexical, true, true),
            ["b/", "T20", "a/", "T123", "Zeta", "T2", "T10", "T1"],
            "by file name: zeta.robot > T2.robot > T10.robot > T1.robot"
        );
    }

    #[test]
    fn a_new_sort_keeps_expansion_and_the_same_sort_rebuilds_nothing() {
        let project = sortable();
        let mut tree = tree(&project);
        let folder = Path::new("/p").join("a");
        tree.set_expanded(&format!("dir:{}", folder.display()), false);
        tree.set_expanded("suite:/p/T2.robot", false);
        let expanded = tree.expanded().clone();
        let generation = tree.generation();
        assert!(!tree.set_sort(&project, TreeSort::default()));
        assert_eq!(tree.generation(), generation, "nothing was rebuilt");
        let natural = TreeSort {
            by: SortBy::Natural,
            ..TreeSort::default()
        };
        assert!(tree.set_sort(&project, natural));
        assert_ne!(tree.generation(), generation);
        assert_eq!(tree.expanded(), &expanded);
        assert_eq!(
            labels(&tree),
            [
                "a/", "b/", "T20", "case", "T1", "case", "T2", "T10", "case", "Zeta", "case"
            ],
            "collapsed groups stay collapsed in their new places"
        );
        // A refresh keeps the sort.
        tree.replace_project(&project, &(0..project.tests.len()).collect::<Vec<_>>());
        assert_eq!(tree.sort(), natural);
        assert_eq!(groups(&tree)[4..7], ["T1", "T2", "T10"]);
    }

    #[test]
    fn replace_project_keeps_expanded_and_new_groups_start_collapsed() {
        let mut tree = tree(&nested());
        tree.set_expanded("suite:/project/sub/suite.robot", false);
        let expanded = tree.expanded().clone();
        let mut project = nested();
        project.tests.push(Test {
            id: "id3".into(),
            name: "Other".into(),
            suite_name: "Project.Other".into(),
            path: PathBuf::from("/project/new/other.robot"),
            ..Test::default()
        });
        project.suites.push(Suite {
            name: "Other".into(),
            long_name: "Project.Other".into(),
            path: PathBuf::from("/project/new/other.robot"),
            tests: vec![3],
        });
        tree.replace_project(&project, &[0, 1, 2, 3]);
        assert_eq!(tree.expanded(), &expanded, "expansion is kept as-is");
        assert_eq!(labels(&tree), ["new/", "sub/", "Suite"]);
    }
}
