//! [`Services`]: the one handle adapters hold on the use cases.
//!
//! An adapter builds it from its store once (`Services::new(&state.store)`, in one accessor) and
//! reaches every area through it: `svc.library().album(id)`, `svc.playlists().create(…)`. Each area
//! module adds its accessor in its own `impl Services` block, so adding an area touches one file.
//! The handle is a borrowed pointer: building one per request costs nothing.

use chorus_domain::id::UserId;
use chorus_store::{Store, StoreError, WriteTx};

use crate::error::ServiceError;

/// What a guest's library is numbered: more than there are ever made.
const GUESTS: u32 = 1 << 24;

#[derive(Debug, Clone, Copy)]
pub struct Services<'a> {
    pub(crate) store: &'a Store,
}

impl<'a> Services<'a> {
    pub const fn new(store: &'a Store) -> Self {
        Self { store }
    }

    /// What is shown here depends on who asks: they have a library of their own, or are a guest.
    pub fn keeps_apart(self) -> bool {
        chorus_store::current_library().is_some()
    }

    /// The library what is read here is kept to, by its number; 0 for the first one, or where there is one only.
    /// A guest's has one of its own.
    pub fn library_here(self) -> u32 {
        chorus_store::current_library().map_or(0, |l| u32::try_from(l.raw() - 1).unwrap_or(GUESTS))
    }

    /// Whoever asks here has a library of their own, with folders: not the first one, and not a guest's.
    pub fn has_own_library(self) -> bool {
        (1..GUESTS).contains(&self.library_here())
    }

    /// Run `work` as `user` sees the server: with their own library's files, and nobody else's [G-041]. All that is
    /// read inside keeps to it (chorus-store `own_library`), but not in a task spawned there.
    ///
    /// A member whose own library isn't there yet gets it first.
    ///
    /// # Errors
    /// Whose library it is couldn't be read: then nothing is shown rather than too much.
    pub async fn as_seen_by<F: Future>(self, user: UserId, work: F) -> Result<F::Output, ServiceError> {
        let mut asker = self.store.asker(user).await?;
        // A guest, or a member whose library isn't made yet.
        if asker.is_some_and(|a| a.library.raw() == 0) && self.libraries().made_for(user).await? {
            asker = self.store.asker(user).await?;
        }
        Ok(chorus_store::within(asker, work).await)
    }

    /// Do `work`, the write a client named `uid`, unless it was done already. `is_done`: whether what came of it is a
    /// success.
    ///
    /// # Errors
    /// Whether it was done couldn't be read or noted.
    pub async fn once<T>(
        self,
        uid: &str,
        work: impl Future<Output = T>,
        is_done: impl FnOnce(&T) -> bool,
    ) -> Result<chorus_store::Once<T>, ServiceError> {
        Ok(self.store.once(uid, work, is_done).await?)
    }
}

/// Run `f` in one write transaction, committed only when it succeeds (so a multi-step change is
/// all or nothing). Every area's writes go through here. The store's log names the caller, not this, when the writer
/// was held for long.
#[track_caller]
pub(crate) fn write<T>(
    store: &Store,
    f: impl AsyncFnOnce(&mut WriteTx) -> Result<T, StoreError>,
) -> impl Future<Output = Result<T, ServiceError>> {
    let tx = store.write();
    async move {
        let mut tx = tx.await?;
        let out = f(&mut tx).await?;
        tx.commit().await?;
        Ok(out)
    }
}

/// Declares an area: a struct holding the store, and its accessor on [`Services`].
macro_rules! area {
    ($(#[$m:meta])* $name:ident, $accessor:ident) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy)]
        pub struct $name<'a> {
            pub(crate) store: &'a chorus_store::Store,
        }

        impl<'a> $crate::services::Services<'a> {
            pub const fn $accessor(self) -> $name<'a> {
                $name { store: self.store }
            }
        }
    };
}
pub(crate) use area;

/// Reads (or single-call writes the store already makes atomic) that a service passes on as is:
/// `fn name(args) -> T;` becomes `pub async fn name(&self, args) -> Result<T, ServiceError>`
/// calling the store's method of the same name. Anything with logic is written out by hand.
macro_rules! pass {
    ($($(#[$m:meta])* fn $name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty;)*) => {$(
        $(#[$m])*
        pub async fn $name(&self, $($arg: $ty),*) -> $crate::error::Result<$ret> {
            Ok(self.store.$name($($arg),*).await?)
        }
    )*};
}
pub(crate) use pass;

/// [`pass!`] for one write: the store's `WriteTx` method of the same name in its own transaction
/// ([`write`]), committed when it succeeds.
macro_rules! pass_write {
    ($($(#[$m:meta])* fn $name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty;)*) => {$(
        $(#[$m])*
        pub async fn $name(&self, $($arg: $ty),*) -> $crate::error::Result<$ret> {
            $crate::services::write(self.store, async |tx| tx.$name($($arg),*).await).await
        }
    )*};
}
pub(crate) use pass_write;
