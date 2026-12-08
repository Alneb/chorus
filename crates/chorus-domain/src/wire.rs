//! Stable string names for enums that cross a boundary (database columns, JSON, query strings).
//!
//! [`wire_enum!`] declares an enum **and** its wire names in one list, so there is exactly one
//! place where a variant gets its spelling. It generates:
//! * `ALL`: every variant, in declaration order (the store's tests use it to check that the SQL
//!   `CHECK (… IN (…))` constraint accepts every value, so the schema can't fall behind the enum);
//! * `as_str` (exhaustive `match`) and `parse` (the inverse);
//! * `Serialize`/`Deserialize` through those names, so JSON and SQL spell a value the same way.
//!
//! Renaming a wire string is a data migration, never a code tidy-up: stored rows keep the old one.

/// serde, re-exported for [`wire_enum!`] so crates that use the macro need no serde dependency
/// of their own (macro hygiene: `$crate` paths resolve from the caller).
#[doc(hidden)]
pub use serde as __serde;

/// Declare an enum together with its stable wire names. See the module docs.
#[macro_export]
macro_rules! wire_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = $wire:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        $vis enum $name {
            $( $(#[$vmeta])* $variant ),+
        }

        impl $name {
            /// Every variant, in declaration order.
            pub const ALL: &'static [Self] = &[$( Self::$variant ),+];

            /// The stable wire name.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $( Self::$variant => $wire ),+
                }
            }

            /// The variant with this wire name, if any.
            pub fn parse(s: &str) -> Option<Self> {
                match s {
                    $( $wire => Some(Self::$variant), )+
                    _ => None,
                }
            }
        }

        impl ::core::fmt::Display for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.pad(self.as_str()) // `pad`, so width and alignment flags work in tables
            }
        }

        impl $crate::wire::__serde::Serialize for $name {
            fn serialize<S: $crate::wire::__serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> $crate::wire::__serde::Deserialize<'de> for $name {
            fn deserialize<D: $crate::wire::__serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = <::std::borrow::Cow<'de, str> as $crate::wire::__serde::Deserialize>::deserialize(d)?;
                Self::parse(&s).ok_or_else(|| {
                    $crate::wire::__serde::de::Error::unknown_variant(&s, &[$( $wire ),+])
                })
            }
        }
    };
}

#[cfg(test)]
mod tests {
    crate::wire_enum! {
        /// A test enum.
        enum Fruit {
            Apple = "apple",
            /// With a doc comment.
            BloodOrange = "blood_orange",
        }
    }

    #[test]
    fn names_round_trip_through_str_and_json() {
        for f in Fruit::ALL {
            assert_eq!(Fruit::parse(f.as_str()), Some(*f));
            let json = serde_json::to_string(f).unwrap();
            assert_eq!(serde_json::from_str::<Fruit>(&json).unwrap(), *f);
        }
        assert_eq!(serde_json::to_string(&Fruit::BloodOrange).unwrap(), "\"blood_orange\"");
        assert!(serde_json::from_str::<Fruit>("\"pear\"").is_err());
        assert_eq!(Fruit::parse("Apple"), None); // case matters: the wire name is exact
    }
}
