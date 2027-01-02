//! A single transient, immutable publication for the first usable projection.
//! This primitive has no disk/cache/network access and never replaces a prior
//! preview with later data. The enclosing resolver owns cancellation/finality.
use std::sync::{Arc, Mutex};

pub(super) struct FirstUsable<T>(Mutex<Option<Arc<T>>>);

impl<T> Default for FirstUsable<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

impl<T> FirstUsable<T> {
    pub(super) fn publish(&self, value: T) -> Option<Arc<T>> {
        let mut stored = self.0.lock().ok()?;
        if stored.is_some() {
            return None;
        }
        let value = Arc::new(value);
        *stored = Some(value.clone());
        Some(value)
    }

    pub(super) fn get(&self) -> Option<Arc<T>> {
        self.0.lock().ok()?.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_projection_is_immutable_and_shared() {
        let slot = FirstUsable::default();
        assert!(slot.get().is_none());
        let initial = slot.publish(720).unwrap();
        let peer = slot.get().unwrap();
        assert!(Arc::ptr_eq(&initial, &peer));
        assert!(slot.publish(1080).is_none());
        assert_eq!(*slot.get().unwrap(), 720);
    }

    #[test]
    fn simultaneous_publishers_have_only_one_winner() {
        let slot = Arc::new(FirstUsable::default());
        let handles = (0..8)
            .map(|n| {
                let slot = slot.clone();
                std::thread::spawn(move || slot.publish(n).is_some())
            })
            .collect::<Vec<_>>();
        assert_eq!(
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .filter(|won| *won)
                .count(),
            1
        );
        assert!(slot.get().is_some());
    }
}
