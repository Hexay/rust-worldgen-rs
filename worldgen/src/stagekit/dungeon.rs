//! What `GenerateDungeonBase` and `GenerateDungeonGrid` share with each other and with the monument
//! stages: the dungeon prefab dumps, `dungeon.json`'s grid record, and the baked component library.

pub(crate) mod bake;
pub(crate) mod base_dump;
pub(crate) mod grid_dump;
pub(crate) mod runfile;
