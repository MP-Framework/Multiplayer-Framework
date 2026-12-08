//! Decorators: named values kept on an entity. Checked live (ints and bools).
//!
//! A decorator must be registered once, with its type, before it is set. The
//! story leaves the registry locked in free roam, so [`register`] unlocks it,
//! registers, and locks it again.
//!
//! ```ignore
//! decor::register(&m, "my_owner", decor::Kind::Int);
//! decor::set_int(&m, ped, "my_owner", 7);
//! assert_eq!(decor::int(&m, ped, "my_owner"), Some(7));
//! ```
//!
//! This build keeps a "networked" flag on a decorator but sends nothing: a
//! multiplayer mod carries the values itself.

use crate::{Args, Guid, Mod, natives::decorator as n};

/// The game's name hash (joaat): how a decorator is named.
pub fn name_hash(name: &str) -> u32 {
    let mut h = 0u32;
    for c in name.bytes() {
        h = h.wrapping_add(u32::from(c.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// A decorator's type, as the registry numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool = 2,
    Int = 3,
}

fn named(name: &str) -> Args {
    Args::new().uint(name_hash(name))
}

fn on(entity: Guid, name: &str) -> Args {
    Args::new().guid(entity).uint(name_hash(name))
}

/// Whether `name` is registered as `kind`.
pub fn registered(m: &Mod, name: &str, kind: Kind) -> bool {
    m.call(n::DECOR_IS_REGISTERED_AS_TYPE, &named(name).int(kind as i32)).is_some_and(|r| r.bool())
}

/// Registers `name` as `kind`; whether it is now.
pub fn register(m: &Mod, name: &str, kind: Kind) -> bool {
    if registered(m, name, kind) {
        return true;
    }
    m.call(n::_DECOR_UNLOCK_REGISTRATION, &Args::new());
    m.call(n::DECOR_REGISTER, &named(name).int(kind as i32));
    m.call(n::_DECOR_LOCK_REGISTRATION, &Args::new());
    registered(m, name, kind)
}

pub fn exists(m: &Mod, entity: Guid, name: &str) -> bool {
    m.call(n::DECOR_EXIST_ON, &on(entity, name)).is_some_and(|r| r.bool())
}

pub fn set_int(m: &Mod, entity: Guid, name: &str, value: i32) -> bool {
    m.call(n::DECOR_SET_INT, &on(entity, name).int(value)).is_some_and(|r| r.bool())
}

pub fn int(m: &Mod, entity: Guid, name: &str) -> Option<i32> {
    exists(m, entity, name).then(|| m.call(n::DECOR_GET_INT, &on(entity, name)).map(|r| r.int())).flatten()
}

pub fn set_bool(m: &Mod, entity: Guid, name: &str, value: bool) -> bool {
    m.call(n::DECOR_SET_BOOL, &on(entity, name).bool(value)).is_some_and(|r| r.bool())
}

pub fn bool(m: &Mod, entity: Guid, name: &str) -> Option<bool> {
    exists(m, entity, name).then(|| m.call(n::DECOR_GET_BOOL, &on(entity, name)).map(|r| r.bool())).flatten()
}

/// Takes the value off the entity.
pub fn remove(m: &Mod, entity: Guid, name: &str) -> bool {
    m.call(n::DECOR_REMOVE, &on(entity, name)).is_some_and(|r| r.bool())
}

#[cfg(test)]
mod tests {
    #[test]
    fn name_hash_is_joaat() {
        assert_eq!(super::name_hash("rain"), 0x54A6_9840);
        assert_eq!(super::name_hash("RAIN"), 0x54A6_9840);
    }
}
