// hyper-shell, no QML counterpart: the data layer (docs/SETTINGS.md section 7): the schema model built from the
// embedded catalogues, the store on the settings files and HyperWM's reports, and the bound values controls edit.
//
// Owner: settings-core.

pub mod binding;
pub mod catalogue;
pub mod hyperde;
pub mod hyperwm;
pub mod hyperwm_writer;
pub mod ipc;
pub mod schema;
pub mod store;

pub use binding::{BoundValue, PropSource, ValueSource, WriteFn};
pub use catalogue::{CatalogueSource, ShellCatalogue};
pub use hyperde::HyperdeCatalogue;
pub use schema::{ColorEncoding, FieldInfo, KeyInfo, KeyKind, KeyRef, SchemaInfo, SchemaModel};
pub use store::{Banner, BannerKind, KeyValue, LuaStoreOptions, Store, StoreError};
