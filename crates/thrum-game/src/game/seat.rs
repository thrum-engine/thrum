/// A run has one home. A native rules trip moves its box to the worker,
/// leaving the presentation free to read only published facts.
pub(super) struct WorldSeat<T>(Option<Box<T>>);

impl<T> WorldSeat<T> {
    pub(super) fn new(world: T) -> Self {
        Self(Some(Box::new(world)))
    }

    pub(super) fn present(&self) -> Option<&T> {
        self.0.as_deref()
    }

    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    pub(super) fn lend(&mut self) -> Box<T> {
        self.0.take().expect("one world per idle worker")
    }

    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    pub(super) fn receive(&mut self, world: Box<T>) {
        assert!(self.0.is_none(), "a trip cannot replace another world");
        self.0 = Some(world);
    }
}

impl<T> std::ops::Deref for WorldSeat<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0
            .as_deref()
            .expect("join the rules trip before querying live state")
    }
}

impl<T> std::ops::DerefMut for WorldSeat<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0
            .as_deref_mut()
            .expect("join the rules trip before mutating live state")
    }
}
