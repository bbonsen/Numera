//! [`Data`], a matrix's elements, shared until changed (copy-on-write).
//!
//! Copying a matrix (`B = A`, passing it to a function, putting it in a cell) copies only
//! a reference; the elements are copied the first time one of the copies is changed. One
//! element is kept inline, so scalars need no allocation at all.
//!
//! `Data` reads like a `[f64]` slice (`d[i]`, `d.len()`, `d.iter()`); writing through
//! `&mut` (`d[i] = x`, `d.iter_mut()`) first makes the elements this matrix's own. The
//! methods that change the length (`push`, `extend`, `resize`, …) are the `Vec` ones.

use std::ops::{Deref, DerefMut};
use std::rc::Rc;

#[derive(Clone)]
pub struct Data(Repr);

#[derive(Clone)]
enum Repr {
    One(f64),
    Many(Rc<Vec<f64>>),
}

impl Data {
    pub fn new() -> Data {
        Data(Repr::Many(Rc::new(Vec::new())))
    }

    /// The elements as a `Vec` this matrix owns, to change its length.
    pub fn vec_mut(&mut self) -> &mut Vec<f64> {
        if let Repr::One(x) = self.0 {
            self.0 = Repr::Many(Rc::new(vec![x]));
        }
        match &mut self.0 {
            Repr::Many(v) => Rc::make_mut(v),
            Repr::One(_) => unreachable!("made a Vec above"),
        }
    }

    /// The elements as a `Vec`, without copying when no other matrix shares them.
    pub fn into_vec(self) -> Vec<f64> {
        match self.0 {
            Repr::One(x) => vec![x],
            Repr::Many(v) => Rc::try_unwrap(v).unwrap_or_else(|v| (*v).clone()),
        }
    }

    pub fn as_slice(&self) -> &[f64] {
        self
    }
    pub fn as_mut_slice(&mut self) -> &mut [f64] {
        self
    }

    /// Whether another matrix shares these elements (so changing them would copy).
    pub fn is_shared(&self) -> bool {
        matches!(&self.0, Repr::Many(v) if Rc::strong_count(v) > 1)
    }

    /// Append one element. Amortized O(1): the `Vec` grows by doubling, and an unshared
    /// one is pushed to directly.
    #[inline]
    pub fn push(&mut self, x: f64) {
        if let Repr::Many(v) = &mut self.0 {
            if let Some(v) = Rc::get_mut(v) {
                v.push(x);
                return;
            }
        }
        self.vec_mut().push(x)
    }
    pub fn extend_from_slice(&mut self, s: &[f64]) {
        self.vec_mut().extend_from_slice(s)
    }
    pub fn resize(&mut self, n: usize, x: f64) {
        if n != self.len() {
            self.vec_mut().resize(n, x)
        }
    }
    pub fn truncate(&mut self, n: usize) {
        if n < self.len() {
            self.vec_mut().truncate(n)
        }
    }
    pub fn clear(&mut self) {
        *self = Data::new();
    }
    pub fn insert(&mut self, i: usize, x: f64) {
        self.vec_mut().insert(i, x)
    }
    pub fn remove(&mut self, i: usize) -> f64 {
        self.vec_mut().remove(i)
    }
    pub fn retain(&mut self, f: impl FnMut(&f64) -> bool) {
        self.vec_mut().retain(f)
    }
    pub fn reserve(&mut self, n: usize) {
        self.vec_mut().reserve(n)
    }
    pub fn drain<R: std::ops::RangeBounds<usize>>(&mut self, r: R) -> std::vec::Drain<'_, f64> {
        self.vec_mut().drain(r)
    }
    pub fn capacity(&self) -> usize {
        match &self.0 {
            Repr::One(_) => 1,
            Repr::Many(v) => v.capacity(),
        }
    }
}

impl Default for Data {
    fn default() -> Data {
        Data::new()
    }
}

impl From<Vec<f64>> for Data {
    fn from(v: Vec<f64>) -> Data {
        match v.as_slice() {
            [x] => Data(Repr::One(*x)),
            _ => Data(Repr::Many(Rc::new(v))),
        }
    }
}

impl From<&[f64]> for Data {
    fn from(v: &[f64]) -> Data {
        Data::from(v.to_vec())
    }
}

impl From<Data> for Vec<f64> {
    fn from(d: Data) -> Vec<f64> {
        d.into_vec()
    }
}

impl Deref for Data {
    type Target = [f64];
    fn deref(&self) -> &[f64] {
        match &self.0 {
            Repr::One(x) => std::slice::from_ref(x),
            Repr::Many(v) => v,
        }
    }
}

impl DerefMut for Data {
    fn deref_mut(&mut self) -> &mut [f64] {
        match &mut self.0 {
            Repr::One(x) => std::slice::from_mut(x),
            Repr::Many(v) => Rc::make_mut(v).as_mut_slice(),
        }
    }
}

impl AsRef<[f64]> for Data {
    fn as_ref(&self) -> &[f64] {
        self
    }
}

impl std::borrow::Borrow<[f64]> for Data {
    fn borrow(&self) -> &[f64] {
        self
    }
}

impl std::fmt::Debug for Data {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl PartialEq for Data {
    fn eq(&self, o: &Data) -> bool {
        **self == **o
    }
}
impl PartialEq<Vec<f64>> for Data {
    fn eq(&self, o: &Vec<f64>) -> bool {
        **self == **o
    }
}
impl PartialEq<[f64]> for Data {
    fn eq(&self, o: &[f64]) -> bool {
        **self == *o
    }
}
impl PartialEq<&[f64]> for Data {
    fn eq(&self, o: &&[f64]) -> bool {
        **self == **o
    }
}
impl<const N: usize> PartialEq<[f64; N]> for Data {
    fn eq(&self, o: &[f64; N]) -> bool {
        **self == *o
    }
}
impl PartialEq<Data> for Vec<f64> {
    fn eq(&self, o: &Data) -> bool {
        **self == **o
    }
}

impl FromIterator<f64> for Data {
    fn from_iter<I: IntoIterator<Item = f64>>(it: I) -> Data {
        Data::from(it.into_iter().collect::<Vec<f64>>())
    }
}

impl<'a> FromIterator<&'a f64> for Data {
    fn from_iter<I: IntoIterator<Item = &'a f64>>(it: I) -> Data {
        Data::from(it.into_iter().copied().collect::<Vec<f64>>())
    }
}

impl Extend<f64> for Data {
    fn extend<I: IntoIterator<Item = f64>>(&mut self, it: I) {
        self.vec_mut().extend(it)
    }
}

impl<'a> Extend<&'a f64> for Data {
    fn extend<I: IntoIterator<Item = &'a f64>>(&mut self, it: I) {
        self.vec_mut().extend(it)
    }
}

impl IntoIterator for Data {
    type Item = f64;
    type IntoIter = std::vec::IntoIter<f64>;
    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl<'a> IntoIterator for &'a Data {
    type Item = &'a f64;
    type IntoIter = std::slice::Iter<'a, f64>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut Data {
    type Item = &'a mut f64;
    type IntoIter = std::slice::IterMut<'a, f64>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_share_until_changed() {
        let a = Data::from(vec![1.0, 2.0, 3.0]);
        let mut b = a.clone();
        assert!(a.is_shared() && b.is_shared());
        b[0] = 9.0;
        assert_eq!(a, [1.0, 2.0, 3.0]);
        assert_eq!(b, [9.0, 2.0, 3.0]);
        assert!(!a.is_shared() && !b.is_shared());
        b.push(4.0);
        assert_eq!(b.len(), 4);
        assert_eq!(a.into_vec(), vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn scalars_are_inline() {
        let mut s = Data::from(vec![5.0]);
        let t = s.clone();
        s[0] = 6.0;
        assert_eq!((s[0], t[0]), (6.0, 5.0));
        s.push(7.0);
        assert_eq!(s, [6.0, 7.0]);
        let e: Data = Vec::new().into();
        assert!(e.is_empty());
    }
}
