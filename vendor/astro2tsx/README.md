Rust-only copy of crates/astro2tsx/src from withastro/compiler-rs at
35c621654ce33fa8b82ef480e14be399a9b5ba49 (MIT, see LICENSE).
The standalone manifest pins the same Biome revision. We omit the Node
bindings, their build script and three N-API enum attributes in types.rs.
The component name range is public for navigation to generated default exports.
Frontmatter anchors are also public. The Node UTF-16 helper is compiled only in tests.
