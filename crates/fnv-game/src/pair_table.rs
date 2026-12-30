//! The latest value of each (detector, target) pair, a row for every detector.
//!
//! It reads as a `BTreeMap` by (detector, target) does: the same methods, the same order.
//! A crowd's pairs grow with the square of its size (400 people within reach of each other
//! make 160,000), and most questions are about one actor: who detects the player (the HUD's
//! sneak word, every frame), whom an actor detects, forget one that left. In one sorted map
//! a question by target walks every pair; here it is one search in each detector's row.

use fnv_sim::FormId;
use std::collections::BTreeMap;

type Key = (FormId, FormId);

/// One detector's targets. The values stay where they were put, so that a new target moves
/// only the short entries of `keys` and `slots`.
#[derive(Debug, Clone)]
pub(crate) struct Row<V> {
    /// (detector, target), by target.
    keys: Vec<Key>,
    /// Where in `values` the value of the key at the same place is.
    slots: Vec<u32>,
    values: Vec<V>,
}

impl<V: Copy> Row<V> {
    fn new() -> Self {
        Row { keys: Vec::new(), slots: Vec::new(), values: Vec::new() }
    }

    pub(crate) fn with_room(targets: usize) -> Self {
        Row { keys: Vec::with_capacity(targets), slots: Vec::with_capacity(targets), values: Vec::with_capacity(targets) }
    }

    /// Add a target after all those it has.
    pub(crate) fn push(&mut self, key: Key, value: V) {
        debug_assert!(self.keys.last().is_none_or(|k| *k < key));
        self.slots.push(self.values.len() as u32);
        self.keys.push(key);
        self.values.push(value);
    }

    fn find(&self, target: FormId) -> Result<usize, usize> {
        self.keys.binary_search_by_key(&target, |k| k.1)
    }

    fn get(&self, target: FormId) -> Option<(&Key, &V)> {
        let k = self.find(target).ok()?;
        Some((&self.keys[k], &self.values[self.slots[k] as usize]))
    }

    fn insert(&mut self, key: Key, value: V) -> Option<V> {
        match self.find(key.1) {
            Ok(k) => Some(std::mem::replace(&mut self.values[self.slots[k] as usize], value)),
            Err(k) => {
                self.keys.insert(k, key);
                self.slots.insert(k, self.values.len() as u32);
                self.values.push(value);
                None
            }
        }
    }

    fn remove(&mut self, target: FormId) -> Option<V> {
        let k = self.find(target).ok()?;
        self.keys.remove(k);
        let slot = self.slots.remove(k);
        let value = self.values.swap_remove(slot as usize);
        // The last value took the freed place.
        let moved = self.values.len() as u32;
        if let Some(s) = self.slots.iter_mut().find(|s| **s == moved) {
            *s = slot;
        }
        Some(value)
    }

    fn iter(&self) -> impl Iterator<Item = (&Key, &V)> {
        self.keys.iter().zip(&self.slots).map(|(k, &s)| (k, &self.values[s as usize]))
    }

    fn iter_mut(&mut self) -> impl Iterator<Item = (&Key, &mut V)> {
        let mut values: Vec<Option<&mut V>> = self.values.iter_mut().map(Some).collect();
        self.keys.iter().zip(&self.slots).filter_map(move |(k, &s)| values[s as usize].take().map(|v| (k, v)))
    }

    fn retain(&mut self, keep: &mut impl FnMut(&Key, &mut V) -> bool) {
        let kept: Vec<bool> = self.keys.iter().zip(&self.slots).map(|(k, &s)| keep(k, &mut self.values[s as usize])).collect();
        if kept.iter().all(|k| *k) {
            return;
        }
        let mut row = Row::new();
        for ((key, &slot), _) in self.keys.iter().zip(&self.slots).zip(&kept).filter(|(_, kept)| **kept) {
            row.push(*key, self.values[slot as usize]);
        }
        *self = row;
    }
}

/// The table (module notes). No row is empty.
#[derive(Debug, Clone)]
pub struct PairTable<V> {
    rows: BTreeMap<FormId, Row<V>>,
}

impl<V> Default for PairTable<V> {
    fn default() -> Self {
        PairTable { rows: BTreeMap::new() }
    }
}

impl<V: Copy> PairTable<V> {
    /// Keep `value` for `key`; returns the one it had.
    pub fn insert(&mut self, key: (FormId, FormId), value: V) -> Option<V> {
        self.rows.entry(key.0).or_insert_with(Row::new).insert(key, value)
    }

    pub fn get(&self, key: &(FormId, FormId)) -> Option<&V> {
        self.rows.get(&key.0)?.get(key.1).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &(FormId, FormId)) -> Option<&mut V> {
        let row = self.rows.get_mut(&key.0)?;
        let k = row.find(key.1).ok()?;
        row.values.get_mut(row.slots[k] as usize)
    }

    pub fn contains_key(&self, key: &(FormId, FormId)) -> bool {
        self.get(key).is_some()
    }

    pub fn remove(&mut self, key: &(FormId, FormId)) -> Option<V> {
        let row = self.rows.get_mut(&key.0)?;
        let value = row.remove(key.1);
        if row.keys.is_empty() {
            self.rows.remove(&key.0);
        }
        value
    }

    /// Every pair, by detector, then by target.
    pub fn iter(&self) -> impl Iterator<Item = (&(FormId, FormId), &V)> {
        self.rows.values().flat_map(Row::iter)
    }

    /// [`PairTable::iter`], to change the values.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&(FormId, FormId), &mut V)> {
        self.rows.values_mut().flat_map(Row::iter_mut)
    }

    /// The pairs of `detector`, by target.
    pub fn of_detector(&self, detector: FormId) -> impl Iterator<Item = (&(FormId, FormId), &V)> {
        self.rows.get(&detector).into_iter().flat_map(Row::iter)
    }

    /// The pairs on `target`, by detector.
    pub fn on_target(&self, target: FormId) -> impl Iterator<Item = (&(FormId, FormId), &V)> {
        self.rows.values().filter_map(move |row| row.get(target))
    }

    /// Keep only the pairs `keep` accepts, asked once each in the order of [`PairTable::iter`].
    pub fn retain(&mut self, mut keep: impl FnMut(&(FormId, FormId), &mut V) -> bool) {
        self.rows.retain(|_, row| {
            row.retain(&mut keep);
            !row.keys.is_empty()
        });
    }

    /// `row` is all there is of `detector` now.
    pub(crate) fn set_row(&mut self, detector: FormId, row: Row<V>) {
        debug_assert!(row.keys.iter().all(|k| k.0 == detector));
        if row.keys.is_empty() {
            self.rows.remove(&detector);
        } else {
            self.rows.insert(detector, row);
        }
    }

    /// Drop every pair of `detector`.
    pub fn remove_detector(&mut self, detector: FormId) {
        self.rows.remove(&detector);
    }

    /// Drop every pair on `target`.
    pub fn remove_target(&mut self, target: FormId) {
        self.rows.retain(|_, row| {
            row.remove(target);
            !row.keys.is_empty()
        });
    }

    pub fn len(&self) -> usize {
        self.rows.values().map(|r| r.keys.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn clear(&mut self) {
        self.rows.clear();
    }
}

impl<V: Copy + PartialEq> PartialEq for PairTable<V> {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detection::{Band, Detection};

    /// A small random number source, the same numbers every run (xorshift).
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: u32) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 32) % u64::from(n)) as u32
        }
    }

    /// The table and a sorted map, given the same random calls, answer alike.
    #[test]
    fn it_answers_as_a_sorted_map_does() {
        for seed in 1..=40u64 {
            let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let people = 2 + dice.below(14);
            let mut table: PairTable<u32> = PairTable::default();
            let mut map: BTreeMap<(FormId, FormId), u32> = BTreeMap::new();
            for step in 0..1500 {
                let key = (FormId(dice.below(people)), FormId(dice.below(people)));
                match dice.below(100) {
                    0..=59 => assert_eq!(table.insert(key, step), map.insert(key, step)),
                    60..=74 => assert_eq!(table.remove(&key), map.remove(&key)),
                    75..=84 => {
                        if let Some(v) = map.get_mut(&key) {
                            *v += 7;
                        }
                        if let Some(v) = table.get_mut(&key) {
                            *v += 7;
                        }
                    }
                    85..=89 => {
                        // One that asks in another order, or twice, would keep others.
                        let (mut a, mut b) = (0u32, 0u32);
                        table.retain(|k, v| {
                            a = a.wrapping_mul(31).wrapping_add(k.0 .0 * 17 + k.1 .0 + *v);
                            *v += 1;
                            a % 5 != 0
                        });
                        map.retain(|k, v| {
                            b = b.wrapping_mul(31).wrapping_add(k.0 .0 * 17 + k.1 .0 + *v);
                            *v += 1;
                            b % 5 != 0
                        });
                    }
                    90..=92 => {
                        table.remove_detector(key.0);
                        map.retain(|k, _| k.0 != key.0);
                    }
                    93..=95 => {
                        table.remove_target(key.1);
                        map.retain(|k, _| k.1 != key.1);
                    }
                    96..=98 => {
                        for (n, (k, v)) in table.iter_mut().enumerate() {
                            *v = v.wrapping_add(n as u32 * 3 + k.0 .0);
                        }
                        for (n, (k, v)) in map.iter_mut().enumerate() {
                            *v = v.wrapping_add(n as u32 * 3 + k.0 .0);
                        }
                    }
                    _ => {
                        table.clear();
                        map.clear();
                    }
                }
                assert!(table.iter().eq(map.iter()), "seed {seed}, step {step}");
                assert_eq!((table.len(), table.is_empty()), (map.len(), map.is_empty()));
                assert_eq!((table.get(&key), table.contains_key(&key)), (map.get(&key), map.contains_key(&key)));
                assert!(table.of_detector(key.0).eq(map.iter().filter(|(k, _)| k.0 == key.0)));
                assert!(table.on_target(key.1).eq(map.iter().filter(|(k, _)| k.1 == key.1)));
            }
            let copy = table.clone();
            assert_eq!(copy, table);
            table.insert((FormId(people), FormId(people)), 0);
            assert_ne!(copy, table);
        }
    }

    /// What a round of a crowd costs in the table and in one sorted map.
    #[test]
    #[ignore = "micro-benchmark; prints timings"]
    fn a_round_of_a_crowd() {
        let seen = |n: usize| Detection { value: n as f64, band: if n % 9 == 0 { Band::Detected } else { Band::Hidden }, ..Default::default() };
        let ms = |t: std::time::Instant, n: u32| t.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
        for people in [100usize, 200, 400] {
            // The order the engine measures in: both ways of each pair, in the actors' order,
            // which is not that of their FormIDs.
            let id = |i: usize| FormId(0x100 + ((i * 7919) % 10007) as u32);
            let pairs: Vec<(FormId, FormId)> = (0..people).flat_map(|i| (i + 1..people).flat_map(move |j| [(id(i), id(j)), (id(j), id(i))])).collect();
            let mut table: PairTable<(Detection, f64)> = PairTable::default();
            let mut map: BTreeMap<(FormId, FormId), (Detection, f64)> = BTreeMap::new();
            const ROUNDS: u32 = 20;
            for (name, first) in [("first round", true), ("later round", false)] {
                let rounds = if first { 1 } else { ROUNDS };
                let t = std::time::Instant::now();
                for r in 0..rounds {
                    for (n, k) in pairs.iter().enumerate() {
                        map.insert(*k, (seen(n), f64::from(r)));
                    }
                }
                let old = ms(t, rounds);
                let t = std::time::Instant::now();
                for r in 0..rounds {
                    for (n, k) in pairs.iter().enumerate() {
                        table.insert(*k, (seen(n), f64::from(r)));
                    }
                }
                println!("{people} people, {name}: map {old:.2} ms, table {:.2} ms", ms(t, rounds));
            }
            let t = std::time::Instant::now();
            let mut found = 0;
            for n in 0..ROUNDS as usize {
                found += map.iter().filter(|(k, (d, _))| k.1 == id(n) && d.band == Band::Detected).count();
            }
            let old = ms(t, ROUNDS);
            let t = std::time::Instant::now();
            for n in 0..ROUNDS as usize {
                found -= table.on_target(id(n)).filter(|(_, (d, _))| d.band == Band::Detected).count();
            }
            assert_eq!(found, 0);
            println!("{people} people, who detects one: map {old:.4} ms, table {:.4} ms", ms(t, ROUNDS));
            let t = std::time::Instant::now();
            for _ in 0..ROUNDS {
                map.retain(|_, (_, at)| *at >= 0.0);
            }
            let old = ms(t, ROUNDS);
            let t = std::time::Instant::now();
            for _ in 0..ROUNDS {
                table.retain(|_, (_, at)| *at >= 0.0);
            }
            println!("{people} people, forget the old: map {old:.2} ms, table {:.2} ms", ms(t, ROUNDS));
        }
    }
}
