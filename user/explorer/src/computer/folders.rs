//! The tree holds paths, never directory handles. Only an expanded branch or
//! the ancestors of the current location need to be enumerated.
use super::*;

struct Node {
    item: Handle,
    path: Option<String>,
    loaded: bool,
}

#[derive(Default)]
pub(super) struct Pane {
    nodes: Vec<Node>,
    pub(super) incomplete: bool,
}

impl Pane {
    fn insert(
        &mut self,
        tree: Handle,
        parent: Handle,
        name: &str,
        path: Option<String>,
        icon: u16,
    ) -> Handle {
        let lazy = matches!(icon, art::DRIVE | art::FOLDER);
        let mut text = wide(name);
        let mut entry: TreeInsert = unsafe { core::mem::zeroed() };
        entry.parent = parent;
        entry.after = TVI_LAST as Handle;
        entry.item.mask = TVIF_TEXT | TVIF_IMAGE | TVIF_SELECTEDIMAGE;
        entry.item.text = text.as_mut_ptr();
        entry.item.image = art::small_index(icon);
        entry.item.selected_image = entry.item.image;
        if lazy {
            entry.item.mask |= TVIF_CHILDREN;
            entry.item.children = 1;
        }
        let item = unsafe {
            SendMessageW(tree, TVM_INSERTITEMW, 0, (&raw const entry) as isize) as Handle
        };
        if item.is_null() {
            self.incomplete = true;
        } else {
            self.nodes.push(Node {
                item,
                path,
                loaded: !lazy,
            });
        }
        item
    }

    fn roots(&mut self, tree: Handle) {
        let root = TVI_ROOT as Handle;
        let home = self.insert(tree, root, "My Computer", None, art::COMPUTER);
        if !home.is_null() {
            for drive in drives() {
                self.insert(tree, home, &drive.name, Some(drive.path), art::DRIVE);
            }
            self.insert(
                tree,
                home,
                panel::LOCATION,
                Some(panel::LOCATION.to_string()),
                art::PANEL,
            );
            unsafe { SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, home as isize) };
        }
        if let Ok(path) = documents(false) {
            self.insert(tree, root, "My Documents", Some(path), art::FOLDER);
        }
        self.insert(
            tree,
            root,
            recycle::LOCATION,
            Some(recycle::LOCATION.to_string()),
            art::BIN_ICON,
        );
    }

    fn leaf(tree: Handle, node: &mut Node) {
        let mut leaf: TreeItem = unsafe { core::mem::zeroed() };
        leaf.mask = TVIF_CHILDREN;
        leaf.item = node.item;
        unsafe { SendMessageW(tree, TVM_SETITEMW, 0, (&raw const leaf) as isize) };
        node.loaded = true;
    }

    fn populate(&mut self, tree: Handle, item: Handle, hidden: bool) -> Result<(), u32> {
        let Some(node) = self.nodes.iter_mut().find(|n| n.item == item && !n.loaded) else {
            return Ok(());
        };
        let Some(path) = &node.path else {
            return Ok(());
        };
        let mut children = contents(path)?;
        children.retain(|row| row.directory && (hidden || row.attributes & 2 == 0));
        if children.is_empty() {
            Self::leaf(tree, node);
            return Ok(());
        }
        node.loaded = true;
        Layout::Folder.sort(&mut children, Order::default());
        for row in children {
            if self
                .insert(tree, item, &row.name, Some(row.path), art::FOLDER)
                .is_null()
            {
                break;
            }
        }
        Ok(())
    }

    fn lookup(&self, path: Option<&str>) -> Option<Handle> {
        self.nodes
            .iter()
            .find(|n| match (n.path.as_deref(), path) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            })
            .map(|n| n.item)
    }

    fn select(&mut self, tree: Handle, path: Option<&str>, hidden: bool, leaf: bool) {
        if self.nodes.is_empty() {
            self.roots(tree);
        }
        let caret = unsafe { SendMessageW(tree, TVM_GETNEXTITEM, TVGN_CARET, 0) as Handle };
        let mut target = self
            .nodes
            .iter()
            .find(|n| n.item == caret && n.path.as_deref() == path)
            .map(|n| n.item)
            .or_else(|| self.lookup(path));
        if target.is_none()
            && let Some(path) = path
        {
            // Walk from the closest cached ancestor, including a drive root.
            let mut missing = Vec::new();
            let mut cursor = Some(path.to_string());
            while let Some(part) = cursor {
                if let Some(ancestor) = self.lookup(Some(&part)) {
                    target = Some(ancestor);
                    break;
                }
                cursor = operations::parent(&part);
                missing.push(part);
            }
            for part in missing.iter().rev() {
                let Some(parent) = target else { break };
                if self.populate(tree, parent, hidden).is_err() {
                    target = None;
                    break;
                }
                target = self.lookup(Some(part));
            }
        }
        if leaf
            && let Some(n) = self
                .nodes
                .iter_mut()
                .find(|n| !n.loaded && Some(n.item) == target)
        {
            Self::leaf(tree, n);
        }
        // An explicitly addressed hidden path or one beyond the control's
        // capacity must not leave the previous folder highlighted.
        let target = target.unwrap_or(null_mut());
        if target != caret {
            unsafe { SendMessageW(tree, TVM_SELECTITEM, TVGN_CARET, target as isize) };
        }
    }
}

pub(super) fn invalidate() {
    unsafe {
        if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
            b.pane = None;
        }
    }
}

pub(super) fn sync(w: Handle) {
    unsafe {
        let Some(b) = (&mut *(&raw mut STATE)).as_mut().filter(|b| b.folders) else {
            return;
        };
        let path = b.directory.clone();
        let hidden = b.show_hidden;
        let leaf = !b.rows.iter().any(|r| r.directory);
        // A programmatic selection sends WM_NOTIFY synchronously. Take the
        // model out during this update so it cannot start another navigation.
        let tree = child(w, TREE);
        let mut pane = b.pane.take().unwrap_or_else(|| {
            SendMessageW(tree, TVM_DELETEITEM, 0, TVI_ROOT);
            Pane::default()
        });
        pane.select(tree, path.as_deref(), hidden, leaf);
        if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
            b.pane = Some(pane);
        }
    }
}

pub(super) fn notify(w: Handle, note: &TreeNotification) -> isize {
    unsafe {
        let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
            return 0;
        };
        let Some(pane) = b.pane.as_mut() else {
            return 0;
        };
        let item = note.new.item;
        match note.header.code {
            TVN_ITEMEXPANDINGW if note.action == TVE_EXPAND as u32 => {
                if let Err(error) = pane.populate(note.header.window, item, b.show_hidden) {
                    commands::failure(w, error);
                    return 1;
                }
                InvalidateRect(w, null(), 0);
            }
            TVN_SELCHANGEDW => {
                let Some(node) = pane.nodes.iter().find(|n| n.item == item) else {
                    return 0;
                };
                if node.path != b.directory {
                    let path = node.path.clone();
                    navigate(w, path);
                    // Restore the old selection if opening the new path failed.
                    sync(w);
                    SetFocus(child(w, TREE));
                }
            }
            _ => {}
        }
        0
    }
}
