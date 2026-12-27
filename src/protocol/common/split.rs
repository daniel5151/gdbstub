//! Non-generic alternatives to `slice::split` / `slice::splitn` (and `_mut`).
//!
//! `core`'s slice splitters are generic over a predicate closure. Since every
//! closure has a distinct anonymous type, each call site monomorphizes its own
//! copy of the iterator — which adds up quickly across ~40 packet parsers.

use crate::protocol::common::hex::decode_hex;
use crate::protocol::common::hex::decode_hex_buf;
use num_traits::FromPrimitive;

/// Up to two delimiter bytes to split on.
#[derive(Clone, Copy)]
pub struct Delims([u8; 2]);

impl From<u8> for Delims {
    #[inline(always)]
    fn from(delim: u8) -> Delims {
        Delims([delim; 2])
    }
}

impl From<[u8; 2]> for Delims {
    #[inline(always)]
    fn from(delims: [u8; 2]) -> Delims {
        Delims(delims)
    }
}

macro_rules! define_split {
    ($(#[$meta:meta])* $name:ident, $slice:ty, $split_at:ident, $split_first:ident) => {
        $(#[$meta])*
        pub struct $name<'a> {
            rest: Option<$slice>,
            /// Remaining number of splits to perform on `rest`.
            splits: usize,
            delims: Delims,
        }

        impl<'a> Iterator for $name<'a> {
            type Item = $slice;

            // intentionally out-of-line so all callers share a single copy
            #[inline(never)]
            fn next(&mut self) -> Option<Self::Item> {
                let rest = self.rest.take()?;
                if self.splits == 0 {
                    return Some(rest);
                }

                let Delims([a, b]) = self.delims;
                let Some(idx) = rest.iter().position(|&c| c == a || c == b) else {
                    return Some(rest);
                };

                self.splits -= 1;
                // infallible in practice, but checked methods keep this panic-free
                let (head, tail) = rest.$split_at(idx)?;
                let (_delim, tail) = tail.$split_first()?;
                self.rest = Some(tail);
                Some(head)
            }
        }

        impl $name<'_> {
            /// Split and hex-decode the next field via [`decode_hex`],
            /// returning `None` if missing or malformed.
            #[inline(always)]
            pub fn next_hex<I: FromPrimitive>(&mut self) -> Option<I> {
                I::from_u64(self.next_hex_u64()?)
            }

            // Most packet fields are hex-encoded; fusing `next()` + hex
            // decoding into one out-of-line call halves the call/branch
            // overhead at each parser site.
            #[inline(never)]
            fn next_hex_u64(&mut self) -> Option<u64> {
                decode_hex(self.next()?).ok()
            }
        }
    };
}

define_split!(
    /// See [`SplitExt::split_on`].
    Split,
    &'a [u8],
    split_at_checked,
    split_first
);
define_split!(
    /// See [`SplitExt::split_on_mut`].
    SplitMut,
    &'a mut [u8],
    split_at_mut_checked,
    split_first_mut
);

impl<'a> SplitMut<'a> {
    /// Split and hex-decode the next field _in place_ via [`decode_hex_buf`],
    /// returning `None` if missing or malformed.
    // (see `next_hex_u64` above for why this is `#[inline(never)]`)
    #[inline(never)]
    pub fn next_hex_buf(&mut self) -> Option<&'a mut [u8]> {
        decode_hex_buf(self.next()?).ok()
    }
}

pub trait SplitExt {
    /// Like `slice::split`, splitting on one or two bytes instead of a closure.
    fn split_on(&self, delims: impl Into<Delims>) -> Split<'_>;

    /// Like `slice::split_mut`, splitting on one or two bytes instead of a
    /// closure.
    fn split_on_mut(&mut self, delims: impl Into<Delims>) -> SplitMut<'_>;

    /// Like `slice::splitn`, splitting on one or two bytes instead of a
    /// closure.
    fn splitn_on(&self, n: usize, delims: impl Into<Delims>) -> Split<'_>;

    /// Like `slice::splitn_mut`, splitting on one or two bytes instead of a
    /// closure.
    fn splitn_on_mut(&mut self, n: usize, delims: impl Into<Delims>) -> SplitMut<'_>;
}

impl SplitExt for [u8] {
    #[inline(always)]
    fn split_on(&self, delims: impl Into<Delims>) -> Split<'_> {
        self.splitn_on(usize::MAX, delims)
    }

    #[inline(always)]
    fn split_on_mut(&mut self, delims: impl Into<Delims>) -> SplitMut<'_> {
        self.splitn_on_mut(usize::MAX, delims)
    }

    #[inline(always)]
    fn splitn_on(&self, n: usize, delims: impl Into<Delims>) -> Split<'_> {
        Split {
            rest: (n != 0).then_some(self),
            splits: n.saturating_sub(1),
            delims: delims.into(),
        }
    }

    #[inline(always)]
    fn splitn_on_mut(&mut self, n: usize, delims: impl Into<Delims>) -> SplitMut<'_> {
        SplitMut {
            rest: (n != 0).then_some(self),
            splits: n.saturating_sub(1),
            delims: delims.into(),
        }
    }
}
