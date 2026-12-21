//! Counted environment blocks. Mutations build a complete replacement first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Format,
    Capacity,
}
// The leading '=' in a drive-directory entry such as =C:=C:\Apps
// belongs to the name. Only a later '=' separates the value.
fn separator(row: &[u16]) -> Option<usize> {
    row.get(1..)?.iter().position(|u| *u == 61).map(|i| i + 1)
}

fn same(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a == b || (*a <= 127 && *b <= 127 && (*a as u8).eq_ignore_ascii_case(&(*b as u8)))
        })
}
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    units: &'a [u16],
}
impl<'a> View<'a> {
    pub fn parse(units: &'a [u16]) -> Result<Self, Error> {
        let end = units
            .windows(2)
            .position(|w| w == [0, 0])
            .ok_or(Error::Format)?
            + 2;
        let view = Self {
            units: &units[..end],
        };
        for row in view.rows() {
            if separator(row).is_none() {
                return Err(Error::Format);
            }
        }
        Ok(view)
    }
    pub fn units(self) -> &'a [u16] {
        self.units
    }
    pub fn rows(self) -> impl Iterator<Item = &'a [u16]> {
        self.units[..self.units.len() - 1]
            .split(|u| *u == 0)
            .filter(|s| !s.is_empty())
    }
    pub fn get(self, name: &[u16]) -> Option<&'a [u16]> {
        self.rows().find_map(|row| {
            let at = separator(row)?;
            same(&row[..at], name).then_some(&row[at + 1..])
        })
    }
    pub fn expanded_len(self, input: &[u16]) -> Result<usize, Error> {
        let mut at = 0;
        let mut count = 0usize;
        while at < input.len() {
            if input[at] == 37 {
                if let Some(end) = input[at + 1..]
                    .iter()
                    .position(|u| *u == 37)
                    .map(|i| at + i + 1)
                {
                    let value = self.get(&input[at + 1..end]).unwrap_or(&input[at..=end]);
                    count = count.checked_add(value.len()).ok_or(Error::Capacity)?;
                    at = end + 1;
                    continue;
                }
            }
            count = count.checked_add(1).ok_or(Error::Capacity)?;
            at += 1;
        }
        Ok(count)
    }
    /// Unknown percent pairs and unmatched percent signs remain literal.
    pub fn expand(self, input: &[u16], output: &mut [u16]) -> Result<usize, Error> {
        let mut at = 0;
        let mut count = 0;
        while at < input.len() {
            if input[at] == 37 {
                if let Some(end) = input[at + 1..]
                    .iter()
                    .position(|u| *u == 37)
                    .map(|i| at + i + 1)
                {
                    let value = self.get(&input[at + 1..end]).unwrap_or(&input[at..=end]);
                    if value.len() > output.len().saturating_sub(count) {
                        return Err(Error::Capacity);
                    }
                    output[count..count + value.len()].copy_from_slice(value);
                    count += value.len();
                    at = end + 1;
                    continue;
                }
            }
            if count == output.len() {
                return Err(Error::Capacity);
            }
            output[count] = input[at];
            count += 1;
            at += 1;
        }
        Ok(count)
    }
}
#[derive(Clone, Debug)]
pub struct Block<const N: usize> {
    units: [u16; N],
    used: usize,
}
impl<const N: usize> Default for Block<N> {
    fn default() -> Self {
        assert!(N >= 2);
        Self {
            units: [0; N],
            used: 2,
        }
    }
}
impl<const N: usize> Block<N> {
    pub fn view(&self) -> View<'_> {
        View {
            units: &self.units[..self.used],
        }
    }
    pub fn from_units(units: &[u16]) -> Result<Self, Error> {
        let view = View::parse(units)?;
        if view.units.len() > N {
            return Err(Error::Capacity);
        }
        let mut block = Self::default();
        block.units[..view.units.len()].copy_from_slice(view.units);
        block.used = view.units.len();
        Ok(block)
    }
    pub fn set(&mut self, name: &[u16], value: Option<&[u16]>) -> Result<(), Error> {
        if name.is_empty()
            || name.contains(&0)
            || separator(name).is_some()
            || value.is_some_and(|v| v.contains(&0))
        {
            return Err(Error::Format);
        }
        let mut next = [0; N];
        let mut count = 0;
        for row in self.view().rows() {
            let split = separator(row).ok_or(Error::Format)?;
            if same(&row[..split], name) {
                continue;
            }
            if row.len() + 2 > N.saturating_sub(count) {
                return Err(Error::Capacity);
            }
            next[count..count + row.len()].copy_from_slice(row);
            count += row.len() + 1;
        }
        if let Some(value) = value {
            if name.len() + value.len() + 3 > N.saturating_sub(count) {
                return Err(Error::Capacity);
            }
            next[count..count + name.len()].copy_from_slice(name);
            count += name.len();
            next[count] = 61;
            count += 1;
            next[count..count + value.len()].copy_from_slice(value);
            count += value.len() + 1;
        }
        self.units = next;
        self.used = (count + 1).max(2);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drive_directories_round_trip_without_shadowing_regular_names() {
        let drive = b"=C:".map(u16::from);
        let path = b"C:\\Apps".map(u16::from);
        let mut block = Block::<64>::default();
        block.set(&drive, Some(&path)).unwrap();
        block.set(&[67, 58], Some(&[61])).unwrap();
        let mut child = Block::<64>::from_units(block.view().units()).unwrap();
        assert_eq!(child.view().get(&drive), Some(path.as_slice()));
        assert_eq!(child.view().get(&[67, 58]), Some(&[61][..]));
        child.set(&b"=c:".map(u16::from), Some(&[88])).unwrap();
        assert_eq!(child.view().get(&drive), Some(&[88][..]));
        assert_eq!(block.view().get(&drive), Some(path.as_slice()));
        assert_eq!(child.set(&[65, 61], Some(&[66])), Err(Error::Format));
        child.set(&drive, None).unwrap();
        assert_eq!(child.view().get(&drive), None);
        assert!(View::parse(&[61, 67, 58, 0, 0]).is_err());
    }

    #[test]
    fn private_blocks_expand_once_keep_unknown_values_and_refuse_capacity_atomically() {
        let mut block = Block::<64>::default();
        block.set(&[65], Some(&[66, 67])).unwrap();
        let inherited = block.clone();
        block.set(&[97], Some(&[68])).unwrap();
        assert_eq!(inherited.view().get(&[97]), Some(&[66, 67][..]));
        let mut output = [0; 64];
        let n = block
            .view()
            .expand(&[37, 65, 37, 32, 37, 88, 37, 37], &mut output)
            .unwrap();
        assert_eq!(&output[..n], &[68, 32, 37, 88, 37, 37]);
        let before = block.view().units().to_vec();
        assert_eq!(block.set(&[66], Some(&[65; 64])), Err(Error::Capacity));
        assert_eq!(block.view().units(), before);
        block.set(&[65], None).unwrap();
        assert_eq!(block.view().units(), &[0, 0]);
        assert!(matches!(View::parse(&[65, 0, 0]), Err(Error::Format)));
    }
}
