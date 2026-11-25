//! Small inline collection with a stable public convenience API.
//! Storage, initialization and iterator drop safety belong to ArrayVec.
use core::{
    fmt,
    ops::{Deref, DerefMut},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineVec<T, const N: usize>(arrayvec::ArrayVec<T, N>);
impl<T, const N: usize> InlineVec<T, N> {
    pub const fn new() -> Self {
        Self(arrayvec::ArrayVec::new_const())
    }
    pub fn one(value: T) -> Self {
        let mut values = Self::new();
        values.push(value);
        values
    }
    pub fn try_push(&mut self, value: T) -> Result<(), T> {
        self.0.try_push(value).map_err(|error| error.element())
    }
    pub fn push(&mut self, value: T) {
        self.0.push(value);
    }
    pub fn try_from_iter(iter: impl IntoIterator<Item = T>) -> Result<Self, CapacityError> {
        let mut values = Self::new();
        for value in iter {
            values
                .try_push(value)
                .map_err(|_| CapacityError { capacity: N })?;
        }
        Ok(values)
    }
}
impl<T, const N: usize> Default for InlineVec<T, N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T, const N: usize> Deref for InlineVec<T, N> {
    type Target = arrayvec::ArrayVec<T, N>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<T, const N: usize> DerefMut for InlineVec<T, N> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl<T, const N: usize> IntoIterator for InlineVec<T, N> {
    type Item = T;
    type IntoIter = arrayvec::IntoIter<T, N>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<'a, T, const N: usize> IntoIterator for &'a InlineVec<T, N> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapacityError {
    pub capacity: usize,
}
impl fmt::Display for CapacityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at most {} values are supported", self.capacity)
    }
}
impl std::error::Error for CapacityError {}

#[cfg(test)]
mod tests {
    use super::InlineVec;
    use std::sync::Arc;
    #[test]
    fn drops_initialized_and_partially_iterated_values() {
        let value = Arc::new(());
        let mut values = InlineVec::<_, 4>::new();
        values.push(value.clone());
        values.push(value.clone());
        assert_eq!(Arc::strong_count(&value), 3);
        let mut iter = values.into_iter();
        drop(iter.next());
        drop(iter);
        assert_eq!(Arc::strong_count(&value), 1);
    }
    #[test]
    fn capacity_errors_drop_all_values() {
        let value = Arc::new(());
        assert!(InlineVec::<_, 1>::try_from_iter([value.clone(), value.clone()]).is_err());
        assert_eq!(Arc::strong_count(&value), 1);
        assert!(InlineVec::<_, 4>::try_from_iter(0..4).is_ok());
        assert!(InlineVec::<_, 0>::try_from_iter([0]).is_err());
    }
}
