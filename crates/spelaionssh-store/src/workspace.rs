//! The workspace to restore (SSH-46, WORK-6): the windows, their tabs and each tab's panes,
//! by connection, as the person left them; and whether the last run of the app ended or was
//! cut short.
//!
//! Only layout and keys: never a session, what was typed or shown, or a secret. A tab comes
//! back waiting to connect; whether it connects is the core's decision, not the store's.

use crate::recent::ConnectionRef;

/// Every window, the first one the app's main window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Workspace {
    pub windows: Vec<SavedWindow>,
}

/// One window: its tabs in the strip's order, which one was in front, and how its files panel
/// was sized.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedWindow {
    pub tabs: Vec<SavedTab>,
    /// The tab in front, by its place in `tabs`.
    pub active: Option<usize>,
    pub files: FilesPanel,
}

/// The sizes the person gave the files panel beside a terminal (SSH-266), for every tab of the
/// window; `None` where they kept the default.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FilesPanel {
    /// The panel's width, in the page's pixels, above 0.
    pub width: Option<f64>,
    /// This machine's list's share of the panel when both lists show, between 0 and 1.
    pub local_share: Option<f64>,
}

impl FilesPanel {
    /// Only what can be a size: a width that is finite and above 0, a share strictly between 0
    /// and 1. Anything else is the default.
    pub fn checked(self) -> Self {
        Self {
            width: self.width.filter(|width| width.is_finite() && *width > 0.0),
            local_share: self
                .local_share
                .filter(|share| share.is_finite() && *share > 0.0 && *share < 1.0),
        }
    }
}

/// One tab of the strip: its layout of panes, the pane with the focus, and whether that pane
/// filled the tab.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedTab {
    pub layout: SavedLayout,
    /// The focused pane, by its place among the layout's panes in order.
    pub focused: usize,
    pub zoomed: bool,
}

/// A tab's panes: one pane, or a split of several layouts side by side or one above another.
#[derive(Debug, Clone, PartialEq)]
pub enum SavedLayout {
    Pane(SavedPane),
    Split {
        direction: SplitDirection,
        /// At least two, each with its share of the room; the shares add up to 1.
        children: Vec<SharedLayout>,
    },
}

/// A layout and its share of its split's room, above 0 and at most 1.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedLayout {
    pub share: f64,
    pub layout: SavedLayout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDirection {
    /// Side by side.
    Row,
    /// One above the other.
    Column,
}

/// A pane: the connection it opens, and a name the person gave its tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPane {
    pub connection: ConnectionRef,
    pub custom_name: Option<String>,
}

/// How the app's previous run ended, as the next start finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviousRun {
    /// No run before this one on this file.
    None,
    /// It ended as the person closed it.
    Ended,
    /// It never said it ended: it crashed, was killed, or is still running elsewhere.
    CutShort,
}

impl SplitDirection {
    pub(crate) fn as_text(self) -> &'static str {
        match self {
            SplitDirection::Row => "row",
            SplitDirection::Column => "column",
        }
    }

    pub(crate) fn from_text(text: &str) -> Option<Self> {
        match text {
            "row" => Some(SplitDirection::Row),
            "column" => Some(SplitDirection::Column),
            _ => None,
        }
    }
}

impl SavedLayout {
    /// How many panes it has.
    pub fn panes(&self) -> usize {
        match self {
            SavedLayout::Pane(_) => 1,
            SavedLayout::Split { children, .. } => {
                children.iter().map(|child| child.layout.panes()).sum()
            }
        }
    }
}

/// One row of `workspace_node`: a layout flattened in preorder.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Node {
    pub(crate) parent: Option<usize>,
    pub(crate) share: f64,
    pub(crate) kind: NodeKind,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NodeKind {
    Split(SplitDirection),
    Pane(SavedPane),
}

/// `layout` as nodes in preorder, each naming its parent.
pub(crate) fn flatten(layout: &SavedLayout) -> Vec<Node> {
    fn walk(layout: &SavedLayout, parent: Option<usize>, share: f64, nodes: &mut Vec<Node>) {
        let index = nodes.len();
        match layout {
            SavedLayout::Pane(pane) => nodes.push(Node {
                parent,
                share,
                kind: NodeKind::Pane(pane.clone()),
            }),
            SavedLayout::Split {
                direction,
                children,
            } => {
                nodes.push(Node {
                    parent,
                    share,
                    kind: NodeKind::Split(*direction),
                });
                for child in children {
                    walk(&child.layout, Some(index), child.share, nodes);
                }
            }
        }
    }
    let mut nodes = Vec::new();
    walk(layout, None, 1.0, &mut nodes);
    nodes
}

/// The layout `nodes` describe, or `None` if they do not make one: no root, a parent that is
/// not a split before its child, or a split with fewer than two children.
pub(crate) fn unflatten(nodes: &[Node]) -> Option<SavedLayout> {
    fn build(nodes: &[Node], index: usize) -> Option<SavedLayout> {
        let node = nodes.get(index)?;
        match &node.kind {
            NodeKind::Pane(pane) => Some(SavedLayout::Pane(pane.clone())),
            NodeKind::Split(direction) => {
                let children = nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, child)| child.parent == Some(index))
                    .map(|(child, node)| {
                        Some(SharedLayout {
                            share: node.share,
                            layout: build(nodes, child)?,
                        })
                    })
                    .collect::<Option<Vec<_>>>()?;
                (children.len() >= 2).then_some(SavedLayout::Split {
                    direction: *direction,
                    children,
                })
            }
        }
    }
    let root = nodes.first()?;
    if root.parent.is_some() {
        return None;
    }
    // Every other node's parent is a split that comes before it.
    let parents_sound = nodes.iter().enumerate().skip(1).all(|(index, node)| {
        node.parent.is_some_and(|parent| {
            parent < index && matches!(nodes.get(parent).map(|p| &p.kind), Some(NodeKind::Split(_)))
        })
    });
    if !parents_sound {
        return None;
    }
    build(nodes, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pane(id: &str) -> SavedLayout {
        SavedLayout::Pane(SavedPane {
            connection: ConnectionRef::personal(id),
            custom_name: None,
        })
    }

    #[test]
    fn a_layout_comes_back_from_its_nodes_as_it_was() {
        let layout = SavedLayout::Split {
            direction: SplitDirection::Row,
            children: vec![
                SharedLayout {
                    share: 0.25,
                    layout: pane("a"),
                },
                SharedLayout {
                    share: 0.75,
                    layout: SavedLayout::Split {
                        direction: SplitDirection::Column,
                        children: vec![
                            SharedLayout {
                                share: 0.5,
                                layout: pane("b"),
                            },
                            SharedLayout {
                                share: 0.5,
                                layout: pane("c"),
                            },
                        ],
                    },
                },
            ],
        };
        let nodes = flatten(&layout);
        assert_eq!(nodes.len(), 5);
        assert_eq!(unflatten(&nodes), Some(layout.clone()));
        assert_eq!(layout.panes(), 3);
    }

    #[test]
    fn nodes_that_make_no_layout_give_none() {
        assert_eq!(unflatten(&[]), None);
        // A split with one child.
        let lonely = vec![
            Node {
                parent: None,
                share: 1.0,
                kind: NodeKind::Split(SplitDirection::Row),
            },
            Node {
                parent: Some(0),
                share: 1.0,
                kind: NodeKind::Pane(SavedPane {
                    connection: ConnectionRef::personal("a"),
                    custom_name: None,
                }),
            },
        ];
        assert_eq!(unflatten(&lonely), None);
        // A pane as a parent.
        let mut under_pane = flatten(&pane("a"));
        under_pane.push(Node {
            parent: Some(0),
            share: 1.0,
            kind: NodeKind::Pane(SavedPane {
                connection: ConnectionRef::personal("b"),
                custom_name: None,
            }),
        });
        assert_eq!(unflatten(&under_pane), None);
    }
}
