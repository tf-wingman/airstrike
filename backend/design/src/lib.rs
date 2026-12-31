//! Turn selected scope into reviewable case families, without executing tests
//! or granting acceptance.

mod family;
pub use family::{Assignment, Link};
mod inventory;
pub use inventory::{DESIGN_PATH, Design};
mod delivery;
mod linking;
mod prompt;
mod stage;
pub use stage::describe;
