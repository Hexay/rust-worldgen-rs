//! Type trees — Unity's self-description of every serialized object.
//!
//! Rust's bundles ship these, which means objects can be read generically instead of by
//! hand-derived layouts. That matters most for MonoBehaviour: the tree carries the game's
//! own C# field names, so a ScriptableObject like TerrainConfig is readable without
//! knowing anything about Rust's source.
//!
//! A tree is a flat node list; `level` encodes the nesting. See `object.rs` for the reader.

use std::io::{self, Read};

pub struct Node {
    pub type_name: String,
    pub name: String,
    pub level: u8,
    pub byte_size: i32,
    pub meta_flag: i32,
}

impl Node {
    /// Bit 14 means "align the cursor to four bytes after this field".
    pub fn aligns(&self) -> bool {
        self.meta_flag & 0x4000 != 0
    }
}

pub struct TypeInfo {
    pub class_id: i32,
    pub nodes: Vec<Node>,
}

/// Names shared by every type tree, referenced by offset with the high bit set instead of
/// being written into each file. The list is fixed by the Unity version and must match
/// byte for byte — an offset lands in the middle of it, not at an index.
const COMMON: &str = concat!(
    "AABB\0AnimationClip\0AnimationCurve\0AnimationState\0Array\0Base\0BitField\0bitset\0",
    "bool\0char\0ColorRGBA\0Component\0data\0deque\0double\0dynamic_array\0FastPropertyName\0",
    "first\0float\0Font\0GameObject\0Generic Mono\0GradientNEW\0GUID\0GUIStyle\0int\0list\0",
    "long long\0map\0Matrix4x4f\0MdFour\0MonoBehaviour\0MonoScript\0m_ByteSize\0m_Curve\0",
    "m_EditorClassIdentifier\0m_EditorHideFlags\0m_Enabled\0m_ExtensionPtr\0m_GameObject\0",
    "m_Index\0m_IsArray\0m_IsStatic\0m_MetaFlag\0m_Name\0m_ObjectHideFlags\0m_PrefabInternal\0",
    "m_PrefabParentObject\0m_Script\0m_StaticEditorFlags\0m_Type\0m_Version\0Object\0pair\0",
    "PPtr<Component>\0PPtr<GameObject>\0PPtr<Material>\0PPtr<MonoBehaviour>\0PPtr<MonoScript>\0",
    "PPtr<Object>\0PPtr<Prefab>\0PPtr<Sprite>\0PPtr<TextAsset>\0PPtr<Texture>\0PPtr<Texture2D>\0",
    "PPtr<Transform>\0Prefab\0Quaternionf\0Rectf\0RectInt\0RectOffset\0second\0set\0short\0size\0",
    "SInt16\0SInt32\0SInt64\0SInt8\0staticvector\0string\0TextAsset\0TextMesh\0Texture\0Texture2D\0",
    "Transform\0TypelessData\0UInt16\0UInt32\0UInt64\0UInt8\0unsigned int\0unsigned long long\0",
    "unsigned short\0vector\0Vector2f\0Vector3f\0Vector4f\0m_ScriptingClassIdentifier\0Gradient\0",
    "Type*\0int2_storage\0int3_storage\0BoundsInt\0m_CorrespondingSourceObject\0m_PrefabInstance\0",
    "m_PrefabAsset\0FileSize\0Hash128\0",
);

/// The high bit selects the shared table over the file's own string buffer.
fn string_at(offset: u32, local: &[u8]) -> String {
    let (buf, off) = if offset & 0x8000_0000 != 0 {
        (COMMON.as_bytes(), (offset & 0x7fff_ffff) as usize)
    } else {
        (local, offset as usize)
    };
    if off >= buf.len() {
        return String::new();
    }
    let end = buf[off..].iter().position(|&c| c == 0).map(|n| off + n).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[off..end]).into_owned()
}

/// Reads the node list and its string buffer. `count` and `string_size` have already been
/// read by the caller, which is the only part of the layout that varies by context.
pub fn read_nodes<R: Read>(r: &mut R, count: usize, string_size: usize) -> io::Result<Vec<Node>> {
    let mut raw = vec![0u8; count * NODE_SIZE];
    r.read_exact(&mut raw)?;
    let mut strings = vec![0u8; string_size];
    r.read_exact(&mut strings)?;

    let mut nodes = Vec::with_capacity(count);
    for chunk in raw.chunks_exact(NODE_SIZE) {
        let le32 = |at: usize| {
            u32::from_le_bytes([chunk[at], chunk[at + 1], chunk[at + 2], chunk[at + 3]])
        };
        nodes.push(Node {
            level: chunk[2],
            type_name: string_at(le32(4), &strings),
            name: string_at(le32(8), &strings),
            byte_size: le32(12) as i32,
            meta_flag: le32(20) as i32,
        });
    }
    Ok(nodes)
}

/// Serialized version 19 and later: version u16, level u8, flags u8, two string offsets,
/// byte size, index, meta flag, then a 64-bit reference type hash.
pub const NODE_SIZE: usize = 32;
