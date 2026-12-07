//! The handles of an entity (`user::One`, `user::Many` and `user::Update`), generated in the
//! module of its columns by `#[ergol]`.
//!
//! They wrap the generic [`One`](crate::One), [`Many`](crate::Many) and
//! [`Update`](crate::Update), adding one `set_<column>` method per column: such methods can only
//! be added to types defined in the crate of the entity.

/// Generates the handles of `$entity`, with a `$setter` (documented by `$doc`) per `$column`,
/// taking a `$param` that `$convert` turns into the type of the column.
#[doc(hidden)]
#[macro_export]
macro_rules! __handles {
    ($entity:ident { $(#[$doc:meta] $setter:ident => $column:ident: $param:ty = $convert:path),* $(,)? }) => {
        /// The row of
        #[doc = concat!("[`", stringify!($entity), "`]")]
        /// with a given primary key or unique value, possibly absent.
        ///
        /// Nothing is sent to the database until `fetch`, `delete`, or `execute` after a setter.
        pub struct One($crate::One<$entity>);

        impl ::core::convert::From<$crate::One<$entity>> for One {
            fn from(__one: $crate::One<$entity>) -> One {
                One(__one)
            }
        }

        impl One {
            /// Fetches the row, or `None` if it does not exist.
            pub async fn fetch<'db>(
                self,
                __db: &'db impl $crate::Executor,
            ) -> ::core::result::Result<::core::option::Option<$crate::Tracked<'db, $entity>>, $crate::Error> {
                self.0.fetch(__db).await
            }

            /// Locks the row when fetching it (`FOR UPDATE`), until the end of the transaction.
            pub fn for_update(self) -> One {
                One(self.0.for_update())
            }

            /// Locks the row when fetching it, or fetches `None` if it is locked
            /// (`FOR UPDATE SKIP LOCKED`).
            pub fn skip_locked(self) -> One {
                One(self.0.skip_locked())
            }

            /// Locks the row when fetching it, or fails if it is locked (`FOR UPDATE NOWAIT`).
            pub fn nowait(self) -> One {
                One(self.0.nowait())
            }

            /// Returns `Error::NotFound` if the row does not exist.
            pub async fn delete(self, __db: &impl $crate::Executor) -> ::core::result::Result<(), $crate::Error> {
                self.0.delete(__db).await
            }

            $(
                #[$doc]
                pub fn $setter(self, __value: $param) -> Update {
                    Update(self.0.update().set($column, $convert(__value)))
                }
            )*
        }

        /// The rows of
        #[doc = concat!("[`", stringify!($entity), "`]")]
        /// matching a filter.
        ///
        /// Nothing is sent to the database until `execute`, `first`, `count`, `stream`, `delete`,
        /// or `execute` after a setter.
        pub struct Many($crate::Many<$entity>);

        impl ::core::convert::From<$crate::Many<$entity>> for Many {
            fn from(__many: $crate::Many<$entity>) -> Many {
                Many(__many)
            }
        }

        impl Many {
            /// Keeps the rows matching `filter` (and the previous filters, if any).
            pub fn filter(self, __filter: $crate::Filter<$entity>) -> Many {
                Many(self.0.filter(__filter))
            }

            /// Sorts by `order`, then by the previous orders, if any.
            pub fn order_by(self, __order: $crate::OrderBy<$entity>) -> Many {
                Many(self.0.order_by(__order))
            }

            /// Keeps at most `limit` rows.
            pub fn limit(self, __limit: u64) -> Many {
                Many(self.0.limit(__limit))
            }

            /// Skips the first `offset` rows.
            pub fn offset(self, __offset: u64) -> Many {
                Many(self.0.offset(__offset))
            }

            /// Locks the rows read (`FOR UPDATE`), until the end of the transaction.
            pub fn for_update(self) -> Many {
                Many(self.0.for_update())
            }

            /// Locks the rows read, skipping the locked ones (`FOR UPDATE SKIP LOCKED`).
            pub fn skip_locked(self) -> Many {
                Many(self.0.skip_locked())
            }

            /// Locks the rows read, or fails if one is locked (`FOR UPDATE NOWAIT`).
            pub fn nowait(self) -> Many {
                Many(self.0.nowait())
            }

            /// Fetches the matching rows.
            pub async fn execute<'db>(
                self,
                __db: &'db impl $crate::Executor,
            ) -> ::core::result::Result<::std::vec::Vec<$crate::Tracked<'db, $entity>>, $crate::Error> {
                self.0.execute(__db).await
            }

            /// The first matching row.
            pub async fn first<'db>(
                self,
                __db: &'db impl $crate::Executor,
            ) -> ::core::result::Result<::core::option::Option<$crate::Tracked<'db, $entity>>, $crate::Error> {
                self.0.first(__db).await
            }

            /// The number of matching rows (ignoring the order, limit and offset).
            pub async fn count(self, __db: &impl $crate::Executor) -> ::core::result::Result<i64, $crate::Error> {
                self.0.count(__db).await
            }

            /// Reads the matching rows page by page, in primary key order: see `Many::stream`.
            pub fn stream<X: $crate::Executor>(
                self,
                __db: &X,
            ) -> ::core::result::Result<$crate::Rows<'_, $entity, X>, $crate::Error> {
                self.0.stream(__db)
            }

            /// Deletes the matching rows, returning how many were deleted.
            pub async fn delete(self, __db: &impl $crate::Executor) -> ::core::result::Result<u64, $crate::Error> {
                self.0.delete(__db).await
            }

            $(
                #[$doc]
                pub fn $setter(self, __value: $param) -> Update {
                    Update(self.0.update().set($column, $convert(__value)))
                }
            )*
        }

        /// An update of
        #[doc = concat!("[`", stringify!($entity), "`]")]
        /// rows, sent by `execute`.
        pub struct Update($crate::Update<$entity>);

        impl Update {
            $(
                #[$doc]
                pub fn $setter(self, __value: $param) -> Update {
                    Update(self.0.set($column, $convert(__value)))
                }
            )*

            /// Runs the update, returning how many rows were updated. When updating a `One`,
            /// returns `Error::NotFound` if the row does not exist.
            pub async fn execute(self, __db: &impl $crate::Executor) -> ::core::result::Result<u64, $crate::Error> {
                self.0.execute(__db).await
            }
        }
    };
}
