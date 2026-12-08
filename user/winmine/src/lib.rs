#![no_std]
extern crate alloc;

use alloc::{vec, vec::Vec};

pub mod art;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Ready,
    Playing,
    Won,
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Covered,
    Flagged,
    Open,
}

#[derive(Debug, Clone, Copy)]
pub struct Cell {
    pub mine: bool,
    pub adjacent: u8,
    pub visibility: Visibility,
}

pub struct Board {
    pub width: usize,
    pub height: usize,
    pub mines: usize,
    pub cells: Vec<Cell>,
    pub phase: Phase,
    pub flags: usize,
    seed: u64,
    safe_left: usize,
}

impl Board {
    pub fn new(width: usize, height: usize, mines: usize, seed: u64) -> Self {
        assert!(width > 0 && height > 0 && mines < width * height);
        Self {
            width,
            height,
            mines,
            cells: vec![
                Cell {
                    mine: false,
                    adjacent: 0,
                    visibility: Visibility::Covered
                };
                width * height
            ],
            phase: Phase::Ready,
            flags: 0,
            seed: seed.max(1),
            safe_left: width * height - mines,
        }
    }

    fn neighbors(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let (x, y) = (i % self.width, i / self.width);
        let w = self.width;
        let h = self.height;
        (y.saturating_sub(1)..=(y + 1).min(h - 1))
            .flat_map(move |row| {
                (x.saturating_sub(1)..=(x + 1).min(w - 1)).map(move |col| row * w + col)
            })
            .filter(move |&at| at != i)
    }

    fn random(&mut self) -> u64 {
        // Original, local puzzle PRNG; not intended for cryptographic use.
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    fn populate(&mut self, first: usize) {
        let neighbors: Vec<_> = self.neighbors(first).collect();
        let protect_zone = self.cells.len() - 1 - neighbors.len() >= self.mines;
        let mut candidates: Vec<_> = (0..self.cells.len())
            .filter(|i| *i != first && (!protect_zone || !neighbors.contains(i)))
            .collect();
        for i in 0..self.mines {
            let next = i + (self.random() % (candidates.len() - i) as u64) as usize;
            candidates.swap(i, next);
            self.cells[candidates[i]].mine = true;
        }
        for i in 0..self.cells.len() {
            self.cells[i].adjacent =
                self.neighbors(i).filter(|&j| self.cells[j].mine).count() as u8;
        }
        self.phase = Phase::Playing;
    }

    pub fn toggle_flag(&mut self, index: usize) {
        if !matches!(self.phase, Phase::Ready | Phase::Playing) {
            return;
        }
        if let Some(cell) = self.cells.get_mut(index) {
            match cell.visibility {
                Visibility::Covered => {
                    cell.visibility = Visibility::Flagged;
                    self.flags += 1;
                }
                Visibility::Flagged => {
                    cell.visibility = Visibility::Covered;
                    self.flags -= 1;
                }
                Visibility::Open => {}
            }
        }
    }

    pub fn reveal(&mut self, index: usize) {
        if index >= self.cells.len()
            || !matches!(self.phase, Phase::Ready | Phase::Playing)
            || self.cells[index].visibility == Visibility::Flagged
        {
            return;
        }
        if self.phase == Phase::Ready {
            self.populate(index);
        }
        let mut pending = Vec::new();
        if self.cells[index].visibility == Visibility::Open {
            if self.cells[index].adjacent == 0
                || self
                    .neighbors(index)
                    .filter(|&i| self.cells[i].visibility == Visibility::Flagged)
                    .count()
                    != self.cells[index].adjacent as usize
            {
                return;
            }
            pending.extend(self.neighbors(index));
        } else {
            pending.push(index);
        }
        while let Some(at) = pending.pop() {
            let cell = &mut self.cells[at];
            if cell.visibility != Visibility::Covered {
                continue;
            }
            cell.visibility = Visibility::Open;
            if cell.mine {
                self.phase = Phase::Lost;
                return;
            }
            self.safe_left -= 1;
            if cell.adjacent == 0 {
                pending.extend(self.neighbors(at));
            }
        }
        if self.safe_left == 0 {
            self.phase = Phase::Won;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_click_and_counts() {
        for seed in 1..40 {
            let mut b = Board::new(9, 9, 10, seed);
            b.reveal(40);
            assert_eq!(b.cells[40].adjacent, 0);
            assert_eq!(b.cells.iter().filter(|c| c.mine).count(), 10);
            for i in 0..81 {
                assert_eq!(
                    b.cells[i].adjacent as usize,
                    b.neighbors(i).filter(|&j| b.cells[j].mine).count()
                );
            }
        }
    }
    #[test]
    fn flags_win_and_loss() {
        let mut b = Board::new(9, 9, 10, 55);
        b.toggle_flag(0);
        b.reveal(0);
        assert_eq!(b.phase, Phase::Ready);
        b.toggle_flag(0);
        b.reveal(0);
        for i in 0..81 {
            if !b.cells[i].mine {
                b.reveal(i);
            }
        }
        assert_eq!(b.phase, Phase::Won);
        let mut b = Board::new(9, 9, 10, 11);
        b.reveal(0);
        let mine = b.cells.iter().position(|c| c.mine).unwrap();
        b.reveal(mine);
        assert_eq!(b.phase, Phase::Lost);
    }
}
