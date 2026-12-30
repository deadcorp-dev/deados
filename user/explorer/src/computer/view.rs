//! Classic Explorer icon arrangement and the drive/folder information pane.
use super::*;
use gui::rect;
pub(super) const TOP: i32 = 61;
const CELL: i32 = 86;
const LINE: i32 = 73;
const TOOLS: [(u16, &str, i32); 12] = [
    (BACK, "Back", 62),
    (FORWARD, "Forward", 29),
    (UP, "Up", 29),
    (FIND, "Search", 72),
    (FOLDERS, "Folders", 74),
    (CUT, "Cut", 29),
    (COPY, "Copy", 29),
    (PASTE, "Paste", 29),
    (DELETE, "Delete", 29),
    (NEW, "New Folder", 29),
    (REFRESH, "Refresh", 29),
    (DETAILS, "Details", 70),
];

pub(super) fn split(area: Rect, b: &Browser) -> i32 {
    if !b.folders || area.right < 324 || area.bottom < TOP + 84 {
        0
    } else {
        b.pane_width.clamp(126, area.right - 170)
    }
}

fn tools(b: &Browser, area: Rect) -> impl Iterator<Item = (u16, &'static str, Rect)> {
    let bin = b.in_bin();
    let details = b.details;
    let split = split(area, b);
    let mut x = 4;
    TOOLS
        .into_iter()
        .filter_map(move |(id, title, width)| {
            let (id, title, width) = match (bin, id) {
                (true, CUT) => (RESTORE, "Restore", 78),
                (true, COPY | PASTE) => return None,
                (true, NEW) => (EMPTY, "Empty Bin", 86),
                _ => (id, title, width),
            };
            if matches!(id, FIND | CUT | RESTORE | DELETE | REFRESH) {
                x += 8;
            }
            let width = if area.right < 548 { 29 } else { width };
            let r = rect(x, 3, width, 28);
            x += width;
            if x > area.right {
                None
            } else if id == DETAILS && details {
                Some((ICONS, "Icons", r))
            } else {
                Some((id, title, r))
            }
        })
        .chain((split != 0).then_some((
            HIDE_PANE,
            "Close Folders",
            rect(split - 21, TOP + 2, 17, 16),
        )))
        .chain([(
            LOCATIONS,
            "Locations",
            rect(area.right.max(230) - 127, 36, 18, 22),
        )])
}

pub(super) fn over_up(w: Handle, b: &Browser, x: i32, y: i32) -> bool {
    tools(b, gui::client(w)).any(|(id, _, r)| id == UP && crate::paint::contains(r, x, y))
}

pub(super) fn hit(w: Handle, b: &Browser, x: i32, y: i32) -> Option<usize> {
    let grid = Grid::new(gui::client(w), b);
    if x < grid.left
        || y <= TOP
        || y >= grid.bottom
        || x >= grid.right - if grid.limit != 0 { 16 } else { 0 }
    {
        return None;
    }
    let start = b.top * grid.columns;
    (start..b.rows.len().min(start + grid.visible * grid.columns))
        .find(|&i| crate::paint::contains(grid.item(i - start), x, y))
}

struct Grid {
    left: i32,
    columns: usize,
    visible: usize,
    limit: usize,
    bottom: i32,
    right: i32,
}
impl Grid {
    fn new(area: Rect, b: &Browser) -> Self {
        let count = b.rows.len();
        let split = split(area, b);
        let left = if split != 0 {
            split + 8
        } else if !b.folders && area.right >= 470 {
            166
        } else {
            9
        };
        let bottom = area.bottom - 27;
        let visible = ((bottom - TOP - 3) / LINE).max(1) as usize;
        let mut columns = ((area.right - left - 6) / CELL).max(1) as usize;
        if count > columns * visible {
            columns = ((area.right - left - 22) / CELL).max(1) as usize;
        }
        let limit = count.div_ceil(columns).saturating_sub(visible);
        Self {
            left,
            columns,
            visible,
            limit,
            bottom,
            right: area.right - 5,
        }
    }
    fn item(&self, i: usize) -> Rect {
        rect(
            self.left + (i % self.columns) as i32 * CELL,
            TOP + 11 + (i / self.columns) as i32 * LINE,
            CELL,
            LINE - 5,
        )
    }
    fn thumb(&self, top: usize) -> Rect {
        let track = (self.bottom - TOP - 34).max(0);
        let h = (track * self.visible as i32 / (self.visible + self.limit) as i32)
            .max(14)
            .min(track);
        rect(
            self.right - 16,
            TOP + 18 + (track - h) * top as i32 / self.limit.max(1) as i32,
            16,
            h,
        )
    }
}

pub(super) fn fill(dc: Handle, r: Rect, index: i32) {
    unsafe {
        FillRect(dc, &r, GetSysColorBrush(index));
    }
}
pub(super) fn edge(dc: Handle, r: Rect, inset: bool) {
    let (a, b) = if inset { (16, 20) } else { (20, 16) };
    fill(
        dc,
        Rect {
            bottom: r.top + 1,
            ..r
        },
        a,
    );
    fill(
        dc,
        Rect {
            right: r.left + 1,
            ..r
        },
        a,
    );
    fill(
        dc,
        Rect {
            top: r.bottom - 1,
            ..r
        },
        b,
    );
    fill(
        dc,
        Rect {
            left: r.right - 1,
            ..r
        },
        b,
    );
}
fn width(dc: Handle, s: &[u16]) -> i32 {
    let mut extent = Size {
        width: 0,
        height: 0,
    };
    unsafe {
        GetTextExtentPoint32W(dc, s.as_ptr(), s.len() as i32, &mut extent);
    }
    extent.width
}
// Find the longest fitting UTF-16 prefix without splitting a surrogate pair.
fn fit(dc: Handle, units: &[u16], max: i32) -> usize {
    let (mut lo, mut hi) = (0, units.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(dc, &units[..mid]) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo > 0 && (0xd800..=0xdbff).contains(&units[lo - 1]) {
        lo -= 1;
    }
    lo
}

pub(super) fn text(dc: Handle, label: &str, mut r: Rect, center: bool, color: i32) {
    if r.right <= r.left || r.bottom <= r.top {
        return;
    }
    let mut units = wide(label);
    units.pop();
    let max = r.right - r.left;
    if width(dc, &units) > max {
        units.truncate(fit(dc, &units, max - width(dc, &[46; 3])));
        units.extend_from_slice(&[46; 3]);
    }
    unsafe {
        SetTextColor(dc, GetSysColor(color));
        DrawTextW(
            dc,
            units.as_ptr(),
            units.len() as i32,
            &mut r,
            DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER | u32::from(center),
        );
    }
}
fn label(dc: Handle, name: &str, r: Rect, selected: bool) {
    let units = wide(name);
    let units = &units[..units.len() - 1];
    let limit = r.right - r.left - 8;
    let split = if width(dc, units) <= limit {
        name.len()
    } else {
        let n = fit(dc, units, limit);
        let mut left = n;
        let i = name
            .char_indices()
            .find(|(_, c)| {
                if left == 0 {
                    return true;
                }
                left -= c.len_utf16();
                false
            })
            .map_or(name.len(), |(i, _)| i);
        name[..i]
            .rfind([' ', '-'])
            .filter(|&j| j > 0)
            .map_or(i, |j| j + 1)
    };
    let (a, b) = name.split_at(split);
    for (line, s) in [a, b.trim_start()].into_iter().enumerate() {
        if s.is_empty() {
            continue;
        }
        let y = r.top + 35 + line as i32 * 15;
        let mut t = rect(r.left + 2, y, r.right - r.left - 4, 15);
        if selected {
            let u = wide(s);
            let n = (width(dc, &u[..u.len() - 1]) + 6).min(t.right - t.left);
            t.left = (r.right + r.left - n) / 2;
            t.right = t.left + n;
            fill(dc, t, 13);
        }
        text(dc, s, t, true, if selected { 14 } else { 8 });
    }
}
fn info(dc: Handle, b: &Browser, g: &Grid) {
    if g.left < 100 || g.bottom < TOP + 105 {
        return;
    }
    let selected = b.single();
    let folder = b.directory.as_deref();
    let current = folder
        .map(|p| p.trim_end_matches('\\').rsplit('\\').next().unwrap_or(p))
        .unwrap_or("My Computer");
    let icon = location_icon(folder);
    art::icon(dc, icon, 18, TOP + 16, false, false);
    let old = unsafe { SelectObject(dc, b.heading) };
    text(dc, current, rect(17, TOP + 49, 144, 26), false, 8);
    unsafe {
        SelectObject(dc, old);
    }
    // The thin two-color rule divides the folder title from its description.
    let mut line = [0u32; 132 * 3];
    for (x, pixel) in line.iter_mut().enumerate() {
        let x = x % 132;
        *pixel = if x < 34 {
            0xecac24
        } else {
            0x3366a4 + 0x010101 * ((x - 34) * 9 / 10) as u32
        };
    }
    crate::desktop::blit(dc, 18, TOP + 78, 132, 3, &line);
    let mut y = TOP + 92;
    let mut line = |s: &str, bold: bool| {
        if y + 16 <= g.bottom && !s.is_empty() {
            let font = unsafe {
                SelectObject(
                    dc,
                    if bold {
                        crate::paint::caption_font()
                    } else {
                        GetStockObject(17)
                    },
                )
            };
            text(dc, s, rect(18, y, 138, 16), false, 8);
            unsafe {
                SelectObject(dc, font);
            }
        }
        y += 16;
    };
    if b.marked.len() > 1 {
        line(&format!("{} objects selected", b.marked.len()), true);
        if folder.is_some() && !b.in_panel() {
            let folders = b.selection().filter(|row| row.directory).count();
            let files = b.marked.len() - folders;
            let suffix = |n| if n == 1 { "" } else { "s" };
            line(
                &format!(
                    "{folders} folder{}, {files} file{}",
                    suffix(folders),
                    suffix(files)
                ),
                false,
            );
        }
    } else if let Some(row) = selected {
        line(&row.name, true);
        if b.in_panel() {
            let mut rest = row.detail.as_str();
            while let Some(end) = rest.char_indices().nth(22).map(|(i, _)| i) {
                let split = rest[..end].rfind(' ').unwrap_or(end);
                line(&rest[..split], false);
                rest = rest[split..].trim_start();
            }
            line(rest, false);
            return;
        }
        if b.in_bin() {
            line("Original location:", false);
        }
        line(&row.detail, false);
        line(&row.status, false);
        if let Some((total, free)) = row.space {
            line("", false);
            line(&format!("Free space: {}", size(free)), false);
            line(&format!("Total size: {}", size(total)), false);
            if total > 0 && free <= total && TOP + 204 < g.bottom {
                let r = rect(18, TOP + 194, 132, 11);
                fill(dc, r, 15);
                fill(
                    dc,
                    rect(
                        r.left + 1,
                        r.top + 1,
                        ((total - free) as u128 * 130 / total as u128) as i32,
                        9,
                    ),
                    13,
                );
                edge(dc, r, true);
            }
        }
    } else if b.in_bin() {
        if b.rows.is_empty() {
            line("The bin is empty.", true);
        } else {
            for s in [
                "Select an item and",
                "click Restore to put",
                "it back in its original",
                "location.",
                "",
                "Emptying the bin",
                "permanently deletes",
                "its contents.",
            ] {
                line(s, false);
            }
        }
    } else if b.in_panel() {
        for s in ["Double-click an item", "to view or change", "its settings."] {
            line(s, false);
        }
    } else if folder.is_some() {
        for s in ["Select an item to view", "its description."] {
            line(s, false);
        }
        line("", false);
        line(
            if b.writable {
                "Read and write"
            } else {
                "Read-only volume"
            },
            true,
        );
    } else {
        for s in [
            "Select a drive to view",
            "its description.",
            "",
            "Double-click a drive",
            "to see its contents.",
        ] {
            line(s, false);
        }
    }
}

pub(super) unsafe fn paint(w: Handle) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(w, &mut ps);
        if dc.is_null() {
            return;
        }
        let area = gui::client(w);
        let old = SelectObject(dc, GetStockObject(17));
        let mode = SetBkMode(dc, 1);
        fill(dc, area, 15);
        if let Some(b) = (&*(&raw const STATE)).as_ref() {
            let width = area.right;
            let grid = Grid::new(area, b);
            let split = split(area, b);
            // The command strip shares the menu band above the address panel.
            fill(dc, rect(0, 0, width, 32), 4);
            for y in [0, 32, TOP - 2] {
                edge(dc, rect(0, y, width, 2), true);
            }
            if split != 0 {
                let header = rect(3, TOP, split - 5, 21);
                edge(dc, header, false);
                text(dc, "Folders", rect(8, TOP, split - 33, 20), false, 18);
            }
            for (id, title, r) in tools(b, area) {
                let enabled = commands::allowed(b, id);
                if matches!(id, FIND | CUT | RESTORE | DELETE | REFRESH) {
                    edge(dc, rect(r.left - 5, 5, 2, 24), true);
                }
                let down = enabled
                    && (b.pressed == id
                        || id == FOLDERS && split != 0
                        || id == FIND && b.finding
                        || id == UP
                            && b.gesture
                                .as_ref()
                                .is_some_and(|g| g.over(drag::Target::Parent)));
                if enabled && (down || b.hot == id) {
                    if down {
                        fill(dc, r, 22);
                    }
                    edge(dc, r, down);
                }
                let d = i32::from(down);
                if id == LOCATIONS {
                    edge(dc, r, down);
                    for i in 0..4 {
                        fill(
                            dc,
                            rect(r.left + 5 + i + d, r.top + 10 + i + d, 7 - 2 * i, 1),
                            18,
                        );
                    }
                    continue;
                }
                if id == HIDE_PANE {
                    for i in 0..7 {
                        for x in [4 + i, 10 - i] {
                            fill(dc, rect(r.left + x + d, r.top + 5 + i + d, 2, 1), 18);
                        }
                    }
                    continue;
                }
                art::tool(dc, id, r.left + 3 + d, r.top + 2 + d, !enabled, down);
                if r.right - r.left > 30 {
                    let label = rect(r.left + 29 + d, r.top + d, r.right - r.left - 31, 28);
                    if !enabled {
                        text(
                            dc,
                            title,
                            Rect {
                                left: label.left + 1,
                                top: label.top + 2,
                                ..label
                            },
                            false,
                            20,
                        );
                    }
                    text(dc, title, label, false, if enabled { 18 } else { 17 });
                }
            }
            text(
                dc,
                if b.finding { "Find" } else { "Address" },
                rect(7, 36, 48, 22),
                false,
                18,
            );
            art::small(dc, location_icon(b.directory.as_deref()), 57, 39);
            if !b.details {
                let pane = rect(split + 3, TOP, width - split - 6, grid.bottom - TOP + 2);
                fill(dc, pane, 5);
                edge(dc, pane, true);
                if !b.folders {
                    info(dc, b, &grid);
                }
                let start = b.top.min(grid.limit) * grid.columns;
                for (i, row) in b
                    .rows
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(grid.visible * grid.columns)
                {
                    let r = grid.item(i - start);
                    if r.top + 66 > grid.bottom {
                        break;
                    }
                    let active = b.marked.contains(&i)
                        || b.gesture
                            .as_ref()
                            .is_some_and(|g| g.over(drag::Target::Folder(i)));
                    let cut = b
                        .transfer
                        .as_ref()
                        .is_some_and(|t| t.cut && t.items.iter().any(|src| src.path == row.path));
                    art::icon(
                        dc,
                        row.icon,
                        r.left + (CELL - 32) / 2,
                        r.top,
                        cut || row.attributes & 2 != 0,
                        active,
                    );
                    label(dc, &row.name, r, active);
                    if !active && b.chosen == Some(i) {
                        edge(dc, rect(r.left + (CELL - 36) / 2, r.top - 2, 36, 36), true);
                    }
                }
                if grid.limit > 0 && grid.bottom > TOP + 48 {
                    fill(
                        dc,
                        rect(grid.right - 16, TOP + 2, 16, grid.bottom - TOP - 2),
                        22,
                    );
                    for (y, sign) in [(TOP + 2, -1), (grid.bottom - 16, 1)] {
                        let r = rect(grid.right - 16, y, 16, 16);
                        fill(dc, r, 15);
                        edge(dc, r, false);
                        for j in 0..4 {
                            fill(
                                dc,
                                rect(grid.right - 8 - j, y + 8 + sign * (2 - j), 1 + j * 2, 1),
                                18,
                            );
                        }
                    }
                    let thumb = grid.thumb(b.top.min(grid.limit));
                    fill(dc, thumb, 15);
                    edge(dc, thumb, false);
                }
            }
            let y = area.bottom - 22;
            let split = (width - 148).max(50);
            for (x, n) in [(2, split - 4), (split, width - split - 3)] {
                edge(dc, rect(x, y, n, 20), true);
            }
            let chosen = b.single();
            let left = if let Some(status) = b.gesture.as_ref().and_then(|g| g.status(b)) {
                status
            } else if let Some((_, name, _)) = tools(b, area).find(|(id, _, _)| *id == b.hot) {
                name.to_string()
            } else if b.finding && GetFocus() == child(w, ADDRESS) {
                "Enter a name to find in this folder. F3 finds the next match.".to_string()
            } else if b.folders && b.pane.as_ref().is_some_and(|p| p.incomplete) {
                "Folder tree limit reached. Use the address bar or refresh.".to_string()
            } else if b.marked.len() > 1 {
                format!("{} objects selected", b.marked.len())
            } else if let Some(t) = b.transfer.as_ref().filter(|_| !b.in_panel()) {
                let name = if t.items.len() == 1 {
                    t.items[0].name.clone()
                } else {
                    format!("{} objects", t.items.len())
                };
                format!("{} ready to {}", name, if t.cut { "move" } else { "copy" })
            } else if let Some(row) = chosen {
                if b.in_panel() {
                    row.detail.clone()
                } else if let Some((total, free)) = row.space {
                    format!("{}     {} free of {}", row.name, size(free), size(total))
                } else {
                    format!("{}     {}", row.name, row.status)
                }
            } else {
                format!(
                    "{} object{}{}",
                    b.rows.len(),
                    if b.rows.len() == 1 { "" } else { "s" },
                    if b.hidden.is_empty() {
                        String::new()
                    } else {
                        format!(" ({} hidden)", b.hidden.len())
                    }
                )
            };
            text(dc, &left, rect(8, y + 1, split - 14, 18), false, 18);
            art::small(dc, location_icon(b.directory.as_deref()), split + 5, y + 2);
            text(
                dc,
                if b.directory.is_none() {
                    "My Computer"
                } else if b.in_panel() {
                    panel::LOCATION
                } else if b.in_bin() {
                    recycle::LOCATION
                } else if b.writable {
                    "Read and write"
                } else {
                    "Read-only"
                },
                rect(split + 25, y + 1, (width - split - 31).max(1), 18),
                false,
                18,
            );
        }
        SetBkMode(dc, mode);
        SelectObject(dc, old);
        EndPaint(w, &ps);
    }
}

pub(super) fn reveal(w: Handle, b: &mut Browser) {
    let g = Grid::new(gui::client(w), b);
    if let Some(i) = b.chosen {
        let line = i / g.columns;
        b.top = b.top.min(line).max((line + 1).saturating_sub(g.visible));
    }
    b.top = b.top.min(g.limit);
}

fn choose(b: &mut Browser, index: Option<usize>, ctrl: bool, shift: bool, cursor_only: bool) {
    let Some(i) = index else {
        b.chosen = None;
        b.anchor = None;
        b.marked.clear();
        return;
    };
    if shift {
        let start = b.anchor.or(b.chosen).unwrap_or(i);
        b.anchor = Some(start);
        if !ctrl {
            b.marked.clear();
        }
        b.marked.extend(start.min(i)..=start.max(i));
    } else if !cursor_only {
        b.anchor = Some(i);
        if !ctrl {
            b.marked.clear();
        }
        if !b.marked.insert(i) {
            b.marked.remove(&i);
        }
    }
    b.chosen = Some(i);
}

pub(super) fn select_all(w: Handle) {
    unsafe {
        let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
            return;
        };
        if b.details {
            let mut item: ListItem = core::mem::zeroed();
            item.state_mask = LVIS_SELECTED;
            item.state = LVIS_SELECTED;
            SendMessageW(
                child(w, LIST),
                LVM_SETITEMSTATE,
                usize::MAX,
                (&raw const item) as isize,
            );
        } else {
            b.marked.extend(0..b.rows.len());
            if b.chosen.is_none() {
                b.chosen = b.marked.first().copied();
                b.anchor = b.chosen;
            }
            commands::update(w);
        }
    }
}

pub(super) fn key(w: Handle, key: usize) -> bool {
    unsafe {
        let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
            return false;
        };
        if b.details || b.rows.is_empty() {
            return false;
        }
        let g = Grid::new(gui::client(w), b);
        let ctrl = GetKeyState(17) < 0;
        let shift = GetKeyState(16) < 0;
        let delta = match key {
            32 => 0,
            37 => -1,
            39 => 1,
            38 => -(g.columns as isize),
            40 => g.columns as isize,
            33 => -((g.visible * g.columns) as isize),
            34 => (g.visible * g.columns) as isize,
            36 => -(b.rows.len() as isize),
            35 => b.rows.len() as isize,
            _ => return false,
        };
        let next = Some(if key != 35 && b.chosen.is_none() {
            0
        } else {
            b.chosen
                .unwrap_or(0)
                .saturating_add_signed(delta)
                .min(b.rows.len() - 1)
        });
        choose(b, next, ctrl, shift, ctrl && key != 32);
        reveal(w, b);
        commands::update(w);
        true
    }
}
pub(super) unsafe fn pointer(w: Handle, msg: u32, wp: usize, lp: isize) {
    unsafe {
        let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
            return;
        };
        let (x, y) = gui::coordinates(lp);
        let area = gui::client(w);
        let g = Grid::new(area, b);
        let split = split(area, b);
        let divider =
            split != 0 && (split - 2..split + 3).contains(&x) && (TOP..g.bottom).contains(&y);
        let tool = tools(b, area)
            .find(|(_, _, r)| crate::paint::contains(*r, x, y))
            .map_or(0, |(id, _, _)| id);
        match msg {
            0x20a if !b.details => {
                b.top = b
                    .top
                    .saturating_add_signed(-(wp.wrapping_shr(16) as i16 as isize).signum() * 2)
                    .min(g.limit);
            }
            0x200 => {
                if let Some(offset) = b.splitter {
                    let new_width = (x - offset).clamp(126, (area.right - 170).max(126));
                    if b.pane_width != new_width {
                        b.pane_width = new_width;
                        layout(w);
                    }
                    return;
                } else if let Some((origin, top)) = b.drag {
                    let r = g.thumb(top);
                    let travel = (g.bottom - TOP - 34 - (r.bottom - r.top)).max(1);
                    b.top = (top as i32 + (y - origin) * g.limit as i32 / travel)
                        .clamp(0, g.limit as i32) as usize;
                } else {
                    if b.hot == 0 && b.previous_cursor.is_none() && (tool != 0 || divider) {
                        TrackMouseEvent(&mut MouseTracking {
                            size: size_of::<MouseTracking>() as u32,
                            flags: 2, // TME_LEAVE
                            window: w,
                            hover_time: 0,
                        });
                    }
                    if divider && b.previous_cursor.is_none() {
                        let cursor = LoadCursorW(null_mut(), 32644usize as *const u16);
                        if !cursor.is_null() {
                            b.previous_cursor = Some(SetCursor(cursor));
                        }
                    } else if !divider && let Some(cursor) = b.previous_cursor.take() {
                        SetCursor(cursor);
                    }
                    if b.hot == tool {
                        return;
                    }
                    b.hot = tool;
                }
            }
            0x2a3 => {
                if let Some(cursor) = b.previous_cursor.take() {
                    SetCursor(cursor);
                }
                b.hot = 0;
            }
            0x215 => {
                b.pressed = 0;
                b.drag = None;
                b.splitter = None;
            }
            WM_LBUTTONUP => {
                let pressed = b.pressed;
                b.pressed = 0;
                b.drag = None;
                b.splitter = None;
                if GetCapture() == w {
                    ReleaseCapture();
                }
                if pressed != 0 && tool == pressed {
                    commands::command(w, tool);
                }
            }
            0x201 | 0x203 | 0x204 => {
                if msg == 0x201 && divider {
                    SetCapture(w);
                    if GetCapture() == w {
                        b.splitter = Some(x - split);
                    }
                } else if tool != 0 && msg != 0x204 && commands::allowed(b, tool) {
                    b.pressed = tool;
                    SetCapture(w);
                } else if !b.details && x >= split + 3 && y > TOP && y < g.bottom {
                    if x >= g.right - 16 && g.limit != 0 {
                        let t = g.thumb(b.top);
                        if y < t.top {
                            b.top = b
                                .top
                                .saturating_sub(if y < TOP + 18 { 1 } else { g.visible });
                        } else if y >= t.bottom {
                            b.top = (b.top + if y >= g.bottom - 16 { 1 } else { g.visible })
                                .min(g.limit);
                        } else {
                            b.drag = Some((y, b.top));
                            SetCapture(w);
                        }
                    } else {
                        let hit = hit(w, b, x, y);
                        if msg == 0x204 {
                            if !hit.is_some_and(|i| b.marked.contains(&i)) {
                                choose(b, hit, false, false, false);
                            }
                        } else {
                            choose(b, hit, GetKeyState(17) < 0, GetKeyState(16) < 0, false);
                        }
                        SetFocus(w);
                        commands::update(w);
                        if msg == 0x203 {
                            selected(w);
                        }
                        return;
                    }
                }
            }
            WM_RBUTTONUP if !b.details && x >= split + 3 && y > TOP && y < g.bottom => {
                commands::popup(w)
            }
            _ => return,
        }
        InvalidateRect(w, null(), 0);
    }
}
