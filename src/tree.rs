use std::path::{Path, PathBuf};

use crate::settings::same_dir;

/// Drive root first, down to `path`.
pub fn chain(path: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = path.ancestors().map(Path::to_path_buf).collect();
    v.reverse();
    v
}

struct Node {
    path: PathBuf,
    /// `None` until loaded; an empty list means nothing to expand; a failed load stays `None`, so the node can be retried.
    children: Option<Vec<Node>>,
    expanded: bool,
}

impl Node {
    fn new(path: PathBuf) -> Self {
        Node { path, children: None, expanded: false }
    }

    fn expandable(&self) -> bool {
        self.children.as_ref().is_none_or(|c| !c.is_empty())
    }
}

pub struct TreeRow {
    pub path: PathBuf,
    pub depth: usize,
    pub expanded: bool,
    pub expandable: bool,
}

/// Explorer-style folder tree. Pure state: the app loads children and feeds them in.
pub struct FolderTree {
    roots: Vec<Node>,
    /// `rows()` result; rebuilt by every mutation, so a render never walks the tree.
    visible: Vec<TreeRow>,
}

fn find<'a>(nodes: &'a mut [Node], chain: &[PathBuf]) -> Option<&'a mut Node> {
    let (first, rest) = chain.split_first()?;
    let node = nodes.iter_mut().find(|n| same_dir(&n.path, first))?;
    if rest.is_empty() { Some(node) } else { find(node.children.as_mut()?, rest) }
}

impl FolderTree {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        let mut t = FolderTree { roots: roots.into_iter().map(Node::new).collect(), visible: Vec::new() };
        t.refresh();
        t
    }

    /// Pre-order rows of the expanded nodes.
    pub fn rows(&self) -> &[TreeRow] {
        &self.visible
    }

    fn refresh(&mut self) {
        fn walk(nodes: &[Node], depth: usize, out: &mut Vec<TreeRow>) {
            for n in nodes {
                let expanded = n.expanded && n.expandable();
                out.push(TreeRow { path: n.path.clone(), depth, expanded, expandable: n.expandable() });
                if let (true, Some(c)) = (expanded, &n.children) {
                    walk(c, depth + 1, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.roots, 0, &mut out);
        self.visible = out;
    }

    /// Collapses an expanded node, else expands it. Returns the path whose children must be
    /// loaded when they are not known yet.
    pub fn toggle(&mut self, path: &Path) -> Option<PathBuf> {
        let node = find(&mut self.roots, &chain(path))?;
        let load = if node.expanded {
            node.expanded = false;
            None
        } else if !node.expandable() {
            None
        } else {
            node.expanded = true;
            node.children.is_none().then(|| node.path.clone())
        };
        self.refresh();
        load
    }

    /// A failed read: the node goes back to collapsed with unknown children, so its chevron
    /// stays and the next toggle retries.
    pub fn load_failed(&mut self, path: &Path) {
        if let Some(node) = find(&mut self.roots, &chain(path)) {
            node.expanded = false;
        }
        self.refresh();
    }

    /// Stores a node's subfolders (an empty listing = not expandable).
    /// Subtrees of folders that are still there keep their state. Ignored when the node is gone.
    pub fn set_children(&mut self, path: &Path, dirs: Vec<PathBuf>) {
        let Some(node) = find(&mut self.roots, &chain(path)) else { return };
        let mut old = node.children.take().unwrap_or_default();
        node.children = Some(
            dirs.into_iter()
                .map(|d| match old.iter().position(|o| same_dir(&o.path, &d)) {
                    Some(i) => old.swap_remove(i),
                    None => Node::new(d),
                })
                .collect(),
        );
        self.refresh();
    }

    /// Expands the chain down to `path` (not `path` itself). Returns the ancestors whose
    /// children are unknown, shallowest first; the deeper ones cannot be reached until the
    /// shallower ones are loaded, so call again after each `set_children`. A folder that is
    /// missing from loaded children ends the walk without asking for anything.
    pub fn reveal(&mut self, path: &Path) -> Vec<PathBuf> {
        let chain = chain(path);
        let mut need = Vec::new();
        let mut level = Some(&mut self.roots);
        let mut unknown = false;
        for (i, p) in chain.iter().enumerate() {
            let last = i + 1 == chain.len();
            if unknown {
                if !last {
                    need.push(p.clone());
                }
                continue;
            }
            let Some(node) = level.take().and_then(|l| l.iter_mut().find(|n| same_dir(&n.path, p))) else { break };
            if !last {
                node.expanded = true;
                if node.children.is_none() {
                    need.push(p.clone());
                }
            }
            level = node.children.as_mut();
            unknown = level.is_none();
        }
        self.refresh();
        need
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn view(t: &FolderTree) -> Vec<(String, usize)> {
        t.rows().iter().map(|r| (r.path.display().to_string(), r.depth)).collect()
    }

    fn sample() -> FolderTree {
        let mut t = FolderTree::new(vec![p(r"C:\"), p(r"D:\")]);
        assert_eq!(t.toggle(&p(r"C:\")), Some(p(r"C:\")));
        t.set_children(&p(r"C:\"), vec![p(r"C:\a"), p(r"C:\b")]);
        t
    }

    #[test]
    fn chain_runs_from_drive_root() {
        assert_eq!(chain(&p(r"C:\a\b")), vec![p(r"C:\"), p(r"C:\a"), p(r"C:\a\b")]);
        assert_eq!(chain(&p(r"D:\")), vec![p(r"D:\")]);
    }

    #[test]
    fn rows_are_pre_order_with_depth() {
        let mut t = sample();
        t.toggle(&p(r"C:\a"));
        t.set_children(&p(r"C:\a"), vec![p(r"C:\a\x")]);
        assert_eq!(
            view(&t),
            vec![(r"C:\".into(), 0), (r"C:\a".into(), 1), (r"C:\a\x".into(), 2), (r"C:\b".into(), 1), (r"D:\".into(), 0)]
        );
    }

    #[test]
    fn collapse_hides_descendants_and_expand_needs_no_reload() {
        let mut t = sample();
        assert_eq!(t.toggle(&p(r"C:\")), None);
        assert_eq!(view(&t), vec![(r"C:\".into(), 0), (r"D:\".into(), 0)]);
        assert_eq!(t.toggle(&p(r"C:\")), None);
        assert_eq!(t.rows().len(), 4);
    }

    #[test]
    fn empty_children_make_a_node_not_expandable() {
        let mut t = sample();
        t.set_children(&p(r"C:\a"), vec![]);
        let a = t.rows().iter().find(|r| r.path == p(r"C:\a")).unwrap();
        assert!(!a.expandable && !a.expanded);
        assert_eq!(t.toggle(&p(r"C:\a")), None);
        assert_eq!(t.rows().len(), 4);
        assert!(t.rows().iter().filter(|r| r.path != p(r"C:\a")).all(|r| r.expandable));
    }

    #[test]
    fn failed_load_collapses_and_the_next_toggle_retries() {
        let mut t = FolderTree::new(vec![p(r"C:\")]);
        assert_eq!(t.toggle(&p(r"C:\")), Some(p(r"C:\")));
        t.load_failed(&p(r"C:\"));
        let r = &t.rows()[0];
        assert!(r.expandable && !r.expanded);
        assert_eq!(t.toggle(&p(r"C:\")), Some(p(r"C:\")));
    }

    #[test]
    fn set_children_for_unknown_path_is_ignored() {
        let mut t = sample();
        t.set_children(&p(r"E:\"), vec![p(r"E:\x")]);
        t.set_children(&p(r"C:\zzz"), vec![p(r"C:\zzz\x")]);
        assert_eq!(t.rows().len(), 4);
    }

    #[test]
    fn paths_match_case_insensitively() {
        let mut t = sample();
        assert_eq!(t.toggle(&p(r"c:\A")), Some(p(r"C:\a")));
    }

    #[test]
    fn reveal_asks_for_unknown_ancestors_then_expands() {
        let mut t = FolderTree::new(vec![p(r"C:\")]);
        assert_eq!(t.reveal(&p(r"C:\a\b")), vec![p(r"C:\"), p(r"C:\a")]);
        t.set_children(&p(r"C:\"), vec![p(r"C:\a")]);
        assert_eq!(t.reveal(&p(r"C:\a\b")), vec![p(r"C:\a")]);
        t.set_children(&p(r"C:\a"), vec![p(r"C:\a\b")]);
        assert!(t.reveal(&p(r"C:\a\b")).is_empty());
        assert_eq!(view(&t), vec![(r"C:\".into(), 0), (r"C:\a".into(), 1), (r"C:\a\b".into(), 2)]);
    }

    #[test]
    fn reveal_of_a_missing_folder_asks_for_nothing() {
        let mut t = sample();
        assert!(t.reveal(&p(r"C:\gone\deeper")).is_empty());
        assert!(t.reveal(&p(r"E:\x")).is_empty());
    }
}
