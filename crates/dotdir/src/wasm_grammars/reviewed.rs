// Keep the approval independent of the manifest. See docs/zed-extensions.md.
pub const MAKE: [&str; 6] = [
    "1254d1e5787be8bb944d55d1f6552b6b2b7908272ed498013bfdc07bd7d042dd",
    "f4d32eac2883fc12beb68e17986e52929019c5336fb1e77ac3d2d885a32972c4",
    "31ba605b65ddeb592b083cf976a84b7d7096e4434fba9dd94715888bca34e36f",
    "6ba2a38888f79b9801f96ce34cd28db4357fb1aab0fac483d42293ede9906de4",
    "50acedcb957090379cd21761a617b5f44ebff2ceefda68b3d12119b3dfc51521",
    "c14c6de048cb71ff738f7682c71cca50dd10340f612b2a0bcca2758b56d11cb7",
];

pub(super) fn bundle(id: &str) -> Option<serde_json::Value> {
    let pins = [("make", MAKE)]
        .into_iter()
        .find(|(name, _)| *name == id)?
        .1;
    Some(
        super::FILES
            .into_iter()
            .zip(pins)
            .map(|(name, digest)| (name.into(), serde_json::Value::from(digest)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
    )
}
