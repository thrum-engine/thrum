/// A run has one home. The host can inspect live state only while it is here.
pub(super) struct WorldSeat<T>(Location<T>);

enum Location<T> {
    Here(Box<T>),
    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    Lent(Borrower),
}

/// Each native lane has one identity, reused across trips. An idle or headless
/// world needs no allocation for a lane it may never use.
#[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
#[derive(Clone, Default)]
pub(super) struct Borrower(std::sync::Arc<()>);

impl<T> WorldSeat<T> {
    pub(super) fn new(world: T) -> Self {
        Self(Location::Here(Box::new(world)))
    }

    #[cfg_attr(
        not(all(thrum_play, any(target_os = "macos", target_os = "ios"))),
        expect(
            clippy::unnecessary_wraps,
            reason = "presentation shares one interface across inline and threaded targets"
        )
    )]
    pub(super) fn present(&self) -> Option<&T> {
        match &self.0 {
            Location::Here(world) => Some(world.as_ref()),
            #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
            Location::Lent(_) => None,
        }
    }

    pub(super) fn attached(&self) -> &T {
        self.present()
            .expect("join the rules trip before querying live state")
    }

    pub(super) fn attached_mut(&mut self) -> &mut T {
        match &mut self.0 {
            Location::Here(world) => world.as_mut(),
            #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
            Location::Lent(_) => panic!("join the rules trip before mutating live state"),
        }
    }
}

#[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
impl<T> WorldSeat<T> {
    pub(super) fn lend(&mut self, to: &Borrower) -> Box<T> {
        match std::mem::replace(&mut self.0, Location::Lent(to.clone())) {
            Location::Here(world) => world,
            Location::Lent(_) => unreachable!("one world per idle worker"),
        }
    }

    pub(super) fn awaits(&self, lane: &Borrower) -> bool {
        matches!(&self.0, Location::Lent(to) if std::sync::Arc::ptr_eq(&to.0, &lane.0))
    }

    pub(super) fn receive(&mut self, from: &Borrower, world: Box<T>) {
        assert!(
            self.awaits(from),
            "a trip must return to the session that sent it"
        );
        self.0 = Location::Here(world);
    }
}
