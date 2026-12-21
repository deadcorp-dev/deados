//! The icon grid and report share one ordered list of visible paths.
use super::*;
use core::cmp::Ordering;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    Drives,
    Folder,
    Bin,
    Panel,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Order {
    pub column: usize,
    pub descending: bool,
}

#[derive(Clone, Copy)]
enum Field {
    Drive,
    Name,
    Size,
    Detail,
    Modified,
    Attributes,
    Total,
    Free,
    Status,
    Access,
}

impl Layout {
    pub(super) fn for_path(path: Option<&str>) -> Self {
        match path {
            None => Self::Drives,
            Some(panel::LOCATION) => Self::Panel,
            Some(recycle::LOCATION) => Self::Bin,
            Some(_) => Self::Folder,
        }
    }

    fn columns(self) -> &'static [(Field, &'static str, i32)] {
        use Field::*;
        match self {
            Self::Panel => &[(Name, "Name", 144), (Detail, "Description", 290)],
            Self::Drives => &[
                (Drive, "Drive", 184),
                (Detail, "File System", 116),
                (Total, "Total Size", 96),
                (Free, "Free Space", 96),
                (Status, "Status", 128),
            ],
            Self::Folder => &[
                (Name, "Name", 200),
                (Size, "Size", 82),
                (Detail, "Type", 110),
                (Modified, "Date Modified", 138),
                (Attributes, "Attributes", 90),
            ],
            Self::Bin => &[
                (Name, "Name", 184),
                (Detail, "Original Location", 146),
                (Size, "Size", 76),
                (Modified, "Date Modified", 132),
                (Access, "Access", 82),
            ],
        }
    }

    pub(super) fn labels(self) -> impl ExactSizeIterator<Item = &'static str> {
        self.columns().iter().map(|(_, label, _)| *label)
    }

    pub(super) fn sort(self, rows: &mut [Row], order: Order) {
        let field = self.columns()[order.column].0;
        rows.sort_unstable_by(|a, b| {
            b.directory.cmp(&a.directory).then_with(|| {
                let key = field.compare(a, b);
                let key = if order.descending { key.reverse() } else { key };
                key.then_with(|| text_order(&a.name, &b.name))
                    .then_with(|| text_order(&a.detail, &b.detail))
                    .then_with(|| a.path.cmp(&b.path))
            })
        });
    }
}

fn text_order(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

const FLAGS: [(u32, char); 4] = [(1, 'R'), (2, 'H'), (4, 'S'), (32, 'A')];

fn flags(row: &Row) -> impl Iterator<Item = char> {
    FLAGS
        .into_iter()
        .filter_map(|(bit, letter)| (row.attributes & bit != 0).then_some(letter))
}

impl Field {
    fn compare(self, a: &Row, b: &Row) -> Ordering {
        match self {
            Self::Drive => a.path.cmp(&b.path),
            Self::Name => text_order(&a.name, &b.name),
            Self::Size => a.bytes.cmp(&b.bytes),
            Self::Detail => text_order(&a.detail, &b.detail),
            Self::Modified => (a.written[1], a.written[0]).cmp(&(b.written[1], b.written[0])),
            Self::Attributes => flags(a).cmp(flags(b)),
            Self::Total => a.space.map(|s| s.0).cmp(&b.space.map(|s| s.0)),
            Self::Free => a.space.map(|s| s.1).cmp(&b.space.map(|s| s.1)),
            Self::Status => a.status.cmp(&b.status),
            Self::Access => a.read_only.cmp(&b.read_only),
        }
    }

    fn cell(self, row: &Row) -> Vec<u16> {
        match self {
            Self::Drive | Self::Name => wide(&row.name),
            Self::Detail => wide(&row.detail),
            Self::Size if row.directory => wide(""),
            Self::Size if row.read_only => wide(&size(row.bytes)),
            Self::Size => wide(&row.status),
            Self::Modified => wide(&properties::timestamp(row.written, false)),
            Self::Attributes => wide(&flags(row).collect::<String>()),
            Self::Total => wide(&row.space.map(|s| size(s.0)).unwrap_or_default()),
            Self::Free => wide(&row.space.map(|s| size(s.1)).unwrap_or_default()),
            Self::Status => wide(&row.status),
            Self::Access => wide(if row.read_only {
                "Read-only"
            } else {
                "Writable"
            }),
        }
    }
}

pub(super) unsafe fn populate(list: Handle, layout: Layout, order: Order, rows: &[Row]) {
    unsafe {
        let columns = layout.columns();
        // Rebuild only when the headings change. Save user-resized widths
        // before removing the old columns from the empty report control.
        let previous = (&*(&raw const STATE)).as_ref().and_then(|b| b.report);
        if previous != Some((layout, order)) {
            if let Some((old, _)) = previous {
                let mut widths = [0; 5];
                for i in (0..old.columns().len()).rev() {
                    widths[i] = SendMessageW(list, LVM_GETCOLUMNWIDTH, i, 0) as i32;
                    SendMessageW(list, LVM_DELETECOLUMN, i, 0);
                }
                if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                    b.widths[old as usize] = widths;
                }
            }
            let widths = (&*(&raw const STATE))
                .as_ref()
                .map_or([0; 5], |b| b.widths[layout as usize]);
            for (i, &(field, label, width)) in columns.iter().enumerate() {
                let mut col: ListColumn = core::mem::zeroed();
                let mut text = if i == order.column {
                    let direction = if order.descending { "desc" } else { "asc" };
                    wide(&format!("{label} ({direction})"))
                } else {
                    wide(label)
                };
                col.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM | LVCF_FMT;
                col.format = i32::from(matches!(field, Field::Size | Field::Free | Field::Total));
                col.width = if widths[i] > 0 { widths[i] } else { width };
                col.subitem = i as i32;
                col.text = text.as_mut_ptr();
                if SendMessageW(list, LVM_INSERTCOLUMNW, i, (&raw const col) as isize) < 0 {
                    for j in (0..i).rev() {
                        SendMessageW(list, LVM_DELETECOLUMN, j, 0);
                    }
                    if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                        b.report = None;
                    }
                    return;
                }
            }
            if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                b.report = Some((layout, order));
            }
        }
        for (i, row) in rows.iter().take(4096).enumerate() {
            let mut item: ListItem = core::mem::zeroed();
            item.mask = LVIF_TEXT | LVIF_PARAM;
            item.item = i as i32;
            item.parameter = i as isize;
            for (j, (field, _, _)) in columns.iter().enumerate() {
                let mut text = field.cell(row);
                item.subitem = j as i32;
                item.text = text.as_mut_ptr();
                if j == 0 {
                    if SendMessageW(list, LVM_INSERTITEMW, 0, (&raw const item) as isize) < 0 {
                        return;
                    }
                } else {
                    SendMessageW(list, LVM_SETITEMTEXTW, i, (&raw const item) as isize);
                }
            }
        }
    }
}
