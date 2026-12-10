//! Read-only admission of an LFS 1.1 clean dismount checkpoint. The
//! populated log is never replayed, reset, or written. A clean flag alone
//! is not enough: both restart areas and the final NTFS client restart
//! record must agree and advertise no outstanding recovery tables.
use super::{
    super::storage::{Error, SECTOR},
    format::{CLUSTER, d, decode, q, w},
};

const PAGE: usize = 4096;
const FIRST_LOG_PAGE: u64 = 4 * PAGE as u64;
const MIN_LOG_BYTES: u64 = 50 * PAGE as u64;
const MAX_WRITE_LOG_BYTES: u64 = 4 * 1024 * 1024;
const MAX_READ_LOG_BYTES: u64 = 128 * 1024 * 1024;
const RESTART_HEADER: usize = 30;
const RESTART_AREA: usize = 48;
const CLIENT_RECORD: usize = 160;
const RECORD_HEADER: usize = 48;
const RECORD_PAGE_HEADER: usize = 40;
const NO_CLIENT: u16 = u16::MAX;
const CLEAN_DISMOUNT: u16 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Restart {
    area_at: usize,
    area_length: usize,
    file_size: u64,
    current: u64,
    oldest: u64,
    offset_bits: u32,
    data_offset: usize,
    data_length: usize,
    client_sequence: u16,
}
impl Restart {
    fn position(self, lsn: u64) -> Result<u64, Error> {
        if lsn == 0 || lsn > self.current {
            return Err(Error::Corrupt);
        }
        let position = (lsn & ((1u64 << self.offset_bits) - 1)) * 8;
        if !(FIRST_LOG_PAGE..self.file_size).contains(&position)
            || position as usize % PAGE < self.data_offset
            || position as usize % PAGE + RECORD_HEADER > PAGE
        {
            return Err(Error::Corrupt);
        }
        Ok(position)
    }
}

fn restart(page: &mut [u8; PAGE], size: u64) -> Result<Restart, Error> {
    if &page[..4] != b"RSTR"
        || d(page, 16) != PAGE as u32
        || d(page, 20) != PAGE as u32
        || w(page, 26) != 1
        || w(page, 28) != 1
    {
        // Do not interpret LFS 2.0, CHKD or unknown restart formats as clean.
        return Err(Error::Unsupported);
    }
    let area_at = usize::from(w(page, 24));
    let usa_at = usize::from(w(page, 4));
    let usa_count = usize::from(w(page, 6));
    if q(page, 8) != 0
        || usa_at < RESTART_HEADER
        || usa_count != PAGE / SECTOR + 1
        || usa_at + usa_count * 2 > area_at
        || area_at & 7 != 0
        || area_at + RESTART_AREA > SECTOR - 2
    {
        return Err(Error::Corrupt);
    }
    decode(page, b"RSTR")?;
    let area_length = usize::from(w(page, area_at + 20));
    if area_length < RESTART_AREA || area_at + area_length > PAGE {
        return Err(Error::Corrupt);
    }
    let area = &page[area_at..area_at + area_length];
    let client_at = usize::from(w(area, 22));
    if w(area, 8) != 1
        || client_at < RESTART_AREA
        || client_at & 7 != 0
        || area_at + client_at > SECTOR - 2
        || client_at + CLIENT_RECORD > area.len()
    {
        return Err(Error::Corrupt);
    }
    // This profile admits the XP-and-later explicit clean flag with the
    // sole NTFS client still open. Older closed-client formats are refused.
    let flags = w(area, 14);
    if w(area, 10) != NO_CLIENT
        || w(area, 12) != 0
        || flags & CLEAN_DISMOUNT == 0
        || flags & !3 != 0
    {
        return Err(Error::Unsupported);
    }
    let client = &area[client_at..client_at + CLIENT_RECORD];
    if w(client, 16) != NO_CLIENT
        || w(client, 18) != NO_CLIENT
        || d(client, 28) != 8
        || &client[32..40] != b"N\0T\0F\0S\0"
    {
        return Err(Error::Corrupt);
    }
    let file_size = q(area, 24);
    let data_offset = usize::from(w(area, 38));
    let data_length = d(area, 32) as usize;
    if file_size != size
        || file_size < MIN_LOG_BYTES
        || file_size % PAGE as u64 != 0
        || d(area, 16) != 67 - (64 - file_size.leading_zeros())
        || usize::from(w(area, 36)) != RECORD_HEADER
        || data_offset & 7 != 0
        || data_offset < RECORD_PAGE_HEADER + 2 * (PAGE / SECTOR + 1)
        || data_offset + RECORD_HEADER > PAGE
    {
        return Err(Error::Corrupt);
    }
    // Known NTFS 3.1 restart records written by XP/2003 and Vista onward.
    if !matches!(data_length, 104 | 112) {
        return Err(Error::Unsupported);
    }
    let current = q(area, 0);
    if current != q(client, 8) {
        return Err(Error::Unsupported);
    }
    let checkpoint = Restart {
        area_at,
        area_length,
        file_size,
        current,
        oldest: q(client, 0),
        offset_bits: 64 - d(area, 16),
        data_offset,
        data_length,
        client_sequence: w(client, 20),
    };
    checkpoint.position(checkpoint.oldest)?;
    checkpoint.position(checkpoint.current)?;
    Ok(checkpoint)
}

fn record_page(
    read: &mut impl FnMut(u64, &mut [u8]) -> Result<(), Error>,
    restart: Restart,
    offset: u64,
    page: &mut [u8; PAGE],
) -> Result<(), Error> {
    read(offset, page)?;
    let usa_at = usize::from(w(page, 4));
    let usa_count = usize::from(w(page, 6));
    if usa_at < RECORD_PAGE_HEADER
        || usa_count != PAGE / SECTOR + 1
        || usa_at + usa_count * 2 > restart.data_offset
    {
        return Err(Error::Corrupt);
    }
    decode(page, b"RCRD")?;
    let page_count = w(page, 20);
    let page_position = w(page, 22);
    let next = usize::from(w(page, 24));
    if q(page, 8) != restart.current
        || page_count == 0
        || page_position == 0
        || page_position > page_count
        || next & 7 != 0
        || !(restart.data_offset..=PAGE).contains(&next)
    {
        return Err(Error::Corrupt);
    }
    Ok(())
}

fn validate_checkpoint(
    read: &mut impl FnMut(u64, &mut [u8]) -> Result<(), Error>,
    restart: Restart,
    page: &mut [u8; PAGE],
) -> Result<(), Error> {
    let position = restart.position(restart.current)?;
    let page_at = position / PAGE as u64 * PAGE as u64;
    let within = position as usize % PAGE;
    record_page(read, restart, page_at, page)?;
    let header = &page[within..within + RECORD_HEADER];
    if q(header, 0) != restart.current
        || q(header, 8) != 0
        || q(header, 16) != 0
        || d(header, 24) as usize != restart.data_length
        || w(header, 28) != restart.client_sequence
        || w(header, 30) != 0
        || d(header, 32) != 2
        || d(header, 36) != 0
    {
        return Err(Error::Corrupt);
    }
    let offset = within + RECORD_HEADER;
    let first = restart.data_length.min(PAGE - offset);
    let continuation = first != restart.data_length;
    if w(header, 40) != u16::from(continuation) {
        return Err(Error::Corrupt);
    }
    let mut data = [0; 112];
    data[..first].copy_from_slice(&page[offset..offset + first]);
    let mut end = offset + first;
    if continuation {
        // A bounded NTFS client restart record crosses at most one page.
        // LFS 1.1 wraps after the last regular page, skipping tail copies.
        if q(page, 32) > restart.current {
            return Err(Error::Corrupt);
        }
        let next_page = if page_at + PAGE as u64 == restart.file_size {
            FIRST_LOG_PAGE
        } else {
            page_at + PAGE as u64
        };
        record_page(read, restart, next_page, page)?;
        end = restart.data_offset + restart.data_length - first;
        if end > PAGE {
            return Err(Error::Corrupt);
        }
        data[first..restart.data_length].copy_from_slice(&page[restart.data_offset..end]);
    }
    if d(page, 16) & 1 == 0 || q(page, 32) != restart.current || usize::from(w(page, 24)) < end {
        return Err(Error::Corrupt);
    }
    // Client restart record has no open-attribute, name, dirty-page or
    // transaction recovery tables. Stale transaction records elsewhere
    // in the circular journal are not interpreted or modified.
    if !matches!(d(&data, 0), 0 | 1)
        || d(&data, 4) != 0
        || d(&data, 80) != CLUSTER as u32
        || (16..48).step_by(8).any(|i| q(&data, i) != 0)
        || (48..64).step_by(4).any(|i| d(&data, i) != 0)
    {
        return Err(Error::Unsupported);
    }
    let start = q(&data, 8);
    restart.position(start)?;
    if start < restart.oldest {
        return Err(Error::Corrupt);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum JournalState {
    Erased,
    Clean,
}

pub(super) fn validate(
    size: u64,
    read_only: bool,
    mut read: impl FnMut(u64, &mut [u8]) -> Result<(), Error>,
) -> Result<JournalState, Error> {
    let limit = if read_only {
        MAX_READ_LOG_BYTES
    } else {
        MAX_WRITE_LOG_BYTES
    };
    if size == 0 || size > limit {
        return Err(Error::Unsupported);
    }
    let mut first = [0; PAGE];
    let n = size.min(PAGE as u64) as usize;
    read(0, &mut first[..n])?;
    if first[..n].iter().all(|&b| b == 0xff) {
        // The factory-erased state must hold for the entire stream.
        let mut offset = n as u64;
        while offset < size {
            let n = (size - offset).min(PAGE as u64) as usize;
            read(offset, &mut first[..n])?;
            if first[..n].iter().any(|&b| b != 0xff) {
                return Err(Error::Unsupported);
            }
            offset += n as u64;
        }
        return Ok(JournalState::Erased);
    }
    if !read_only || size < MIN_LOG_BYTES {
        return Err(Error::Unsupported);
    }
    let mut second = [0; PAGE];
    read(PAGE as u64, &mut second)?;
    let checkpoint = restart(&mut first, size)?;
    let other = restart(&mut second, size)?;
    // A valid but stale copy is not permission to use the other one.
    // Require both complete restart areas to agree after USA fixups.
    if checkpoint != other
        || first[checkpoint.area_at..checkpoint.area_at + checkpoint.area_length]
            != second[other.area_at..other.area_at + other.area_length]
    {
        return Err(Error::Unsupported);
    }
    validate_checkpoint(&mut read, checkpoint, &mut first)?;
    Ok(JournalState::Clean)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::format::{pd, pq, protect, pw};
    use super::*;

    fn log(cross: bool, wrap: bool) -> std::vec::Vec<u8> {
        let size = MIN_LOG_BYTES;
        let bits = 67 - (64 - size.leading_zeros());
        let pos = if wrap {
            size - 128
        } else if cross {
            5 * PAGE as u64 - 128
        } else {
            FIRST_LOG_PAGE + 256
        };
        let current = (2u64 << (64 - bits)) | (pos / 8);
        let oldest = current - 8;
        let mut image = std::vec![0xff; size as usize];
        let mut page = [0; PAGE];
        page[..4].copy_from_slice(b"RSTR");
        pw(&mut page, 4, 30);
        pw(&mut page, 6, 9);
        pd(&mut page, 16, PAGE as u32);
        pd(&mut page, 20, PAGE as u32);
        pw(&mut page, 24, 48);
        pw(&mut page, 26, 1);
        pw(&mut page, 28, 1);
        let ra = &mut page[48..48 + 224];
        pq(ra, 0, current);
        pw(ra, 8, 1);
        pw(ra, 10, 0xffff);
        pw(ra, 14, 2);
        pd(ra, 16, bits);
        pw(ra, 20, 224);
        pw(ra, 22, 64);
        pq(ra, 24, size);
        pd(ra, 32, 112);
        pw(ra, 36, 48);
        pw(ra, 38, 64);
        pd(ra, 40, 0x10203040);
        let c = &mut ra[64..];
        pq(c, 0, oldest);
        pq(c, 8, current);
        pw(c, 16, 0xffff);
        pw(c, 18, 0xffff);
        pd(c, 28, 8);
        c[32..40].copy_from_slice(b"N\0T\0F\0S\0");
        for i in 0..2 {
            image[i * PAGE..(i + 1) * PAGE].copy_from_slice(&protect(&mut page).unwrap());
        }
        let mut checkpoint = [0; 112];
        pd(&mut checkpoint, 0, 1);
        pq(&mut checkpoint, 8, oldest);
        pd(&mut checkpoint, 80, CLUSTER as u32);
        let at = pos as usize % PAGE;
        let page_at = pos as usize - at;
        let mut page = [0; PAGE];
        let make_header = |page: &mut [u8; PAGE], end: usize, last: u64| {
            page[..4].copy_from_slice(b"RCRD");
            pw(page, 4, 40);
            pw(page, 6, 9);
            pq(page, 8, current);
            pd(page, 16, 1);
            pw(page, 20, 1);
            pw(page, 22, 1);
            pw(page, 24, end as u16);
            pq(page, 32, last);
        };
        let first = 112.min(PAGE - at - RECORD_HEADER);
        let split = first != 112;
        make_header(
            &mut page,
            if split { at } else { at + RECORD_HEADER + 112 },
            if split { oldest } else { current },
        );
        pq(&mut page, at, current);
        pd(&mut page, at + 24, 112);
        pd(&mut page, at + 32, 2);
        pw(&mut page, at + 40, u16::from(split));
        page[at + 48..at + 48 + first].copy_from_slice(&checkpoint[..first]);
        image[page_at..page_at + PAGE].copy_from_slice(&protect(&mut page).unwrap());
        if split {
            let mut page = [0; PAGE];
            let end = 64 + 112 - first;
            make_header(&mut page, end, current);
            page[64..end].copy_from_slice(&checkpoint[first..]);
            let next = if wrap {
                FIRST_LOG_PAGE as usize
            } else {
                page_at + PAGE
            };
            image[next..next + PAGE].copy_from_slice(&protect(&mut page).unwrap());
        }
        image
    }

    fn check(image: &[u8], read_only: bool) -> Result<(), Error> {
        validate(image.len() as u64, read_only, |offset, buf| {
            let offset = offset as usize;
            buf.copy_from_slice(image.get(offset..offset + buf.len()).ok_or(Error::Device)?);
            Ok(())
        })
        .map(|_| ())
    }
    fn patch(
        image: &mut [u8],
        position: usize,
        signature: &[u8; 4],
        change: impl FnOnce(&mut [u8; PAGE]),
    ) {
        let mut page: [u8; PAGE] = image[position..position + PAGE].try_into().unwrap();
        decode(&mut page, signature).unwrap();
        change(&mut page);
        image[position..position + PAGE].copy_from_slice(&protect(&mut page).unwrap());
    }

    #[test]
    fn clean_restart_requires_matching_pages_and_empty_recovery_tables() {
        for (cross, wrap) in [(false, false), (true, false), (true, true)] {
            let image = log(cross, wrap);
            assert_eq!(check(&image, true), Ok(()));
            assert_eq!(check(&image, false), Err(Error::Unsupported));
        }
        for case in 0..8 {
            let mut image = log(false, false);
            match case {
                0 => patch(&mut image, 0, b"RSTR", |p| pw(p, 48 + 14, 0)),
                1 => patch(&mut image, PAGE, b"RSTR", |p| pd(p, 48 + 40, 1)),
                2 => image[PAGE + 510] ^= 1,
                3 => patch(&mut image, 0, b"RSTR", |p| pw(p, 28, 2)),
                4 => patch(&mut image, 0, b"RSTR", |p| pw(p, 48 + 22, 4096)),
                5 => patch(&mut image, FIRST_LOG_PAGE as usize, b"RCRD", |p| {
                    pq(p, 256 + 48 + 32, 1)
                }),
                6 => patch(&mut image, FIRST_LOG_PAGE as usize, b"RCRD", |p| {
                    pd(p, 256 + 32, 1)
                }),
                _ => patch(&mut image, FIRST_LOG_PAGE as usize, b"RCRD", |p| {
                    pd(p, 256 + 48 + 60, 16)
                }),
            }
            assert!(check(&image, true).is_err(), "invalid journal case {case}");
        }
        let mut image = log(true, true);
        image[FIRST_LOG_PAGE as usize + 510] ^= 1;
        assert_eq!(check(&image, true), Err(Error::Corrupt));
    }

    #[test]
    fn erased_log_requires_erased_tail_and_writable_policy_is_unchanged() {
        let mut image = std::vec![0xff; PAGE * 3];
        assert_eq!(check(&image, true), Ok(()));
        assert_eq!(check(&image, false), Ok(()));
        image[PAGE * 2] = b'R';
        assert_eq!(check(&image, true), Err(Error::Unsupported));
        assert_eq!(check(&image, false), Err(Error::Unsupported));
        let image = log(false, false);
        assert_eq!(
            validate(image.len() as u64, true, |at, buf| {
                if at == PAGE as u64 {
                    return Err(Error::Device);
                }
                buf.copy_from_slice(&image[at as usize..at as usize + buf.len()]);
                Ok(())
            }),
            Err(Error::Device)
        );
    }

    #[test]
    #[ignore = "requires extracted public Windows 10 LFS data (DEADOS_NTFS_LOG_SAMPLES)"]
    fn windows_clean_restart_samples() {
        use std::io::{Read, Seek, SeekFrom};
        let root = std::path::PathBuf::from(std::env::var_os("DEADOS_NTFS_LOG_SAMPLES").unwrap());
        for (name, reads) in [
            ("ntfs-lastaccess.raw.log", 4),
            ("ntfs-ptrn.raw.log", 3),
            ("ntfs-ramslack.raw.log", 3),
            ("ntfs-si-vs-fn.raw.log", 3),
        ] {
            let mut file = std::fs::File::open(root.join(name)).unwrap();
            let size = file.metadata().unwrap().len();
            let mut calls = 0;
            let result = validate(size, true, |at, buf| {
                calls += 1;
                file.seek(SeekFrom::Start(at)).map_err(|_| Error::Device)?;
                file.read_exact(buf).map_err(|_| Error::Device)
            });
            assert_eq!(result, Ok(JournalState::Clean), "{name}");
            assert_eq!(calls, reads, "{name}");
        }
    }
}
