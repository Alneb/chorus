//! [`Services`]: the one handle adapters hold on the use cases.
//!
//! An adapter builds it from its store once (`Services::new(&state.store)`, in one accessor) and
//! reaches every area through it: `svc.library().album(id)`, `svc.playlists().create(…)`. Each area
//! module adds its accessor in its own `impl Services` block, so adding an area touches one file.
//! The handle is a borrowed pointer: building one per request costs nothing.

use chorus_store::{Store, StoreError, WriteTx};

use crate::error::ServiceError;

#[derive(Debug, Clone, Copy)]
pub struct Services<'a> {
    pub(crate) store: &'a Store,
}

impl<'a> Services<'a> {
    pub const fn new(store: &'a Store) -> Self {
        Self { store }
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
