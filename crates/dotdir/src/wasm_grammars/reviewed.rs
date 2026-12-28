// Keep the approval independent of the manifest. See docs/zed-extensions.md.
pub const MAKE: [&str; 6] = [
    "1254d1e5787be8bb944d55d1f6552b6b2b7908272ed498013bfdc07bd7d042dd",
    "f4d32eac2883fc12beb68e17986e52929019c5336fb1e77ac3d2d885a32972c4",
    "31ba605b65ddeb592b083cf976a84b7d7096e4434fba9dd94715888bca34e36f",
    "6ba2a38888f79b9801f96ce34cd28db4357fb1aab0fac483d42293ede9906de4",
    "50acedcb957090379cd21761a617b5f44ebff2ceefda68b3d12119b3dfc51521",
    "c14c6de048cb71ff738f7682c71cca50dd10340f612b2a0bcca2758b56d11cb7",
];

const NGINX: [&str; 6] = [
    "7a38e944a6a877476ef61c9253625068ba993b757522901e02f050415ddf1375",
    "f90d823d5f2de44552eab27195ee04d627948a873c75b54c2b121a05190f490c",
    "c4c724ddd2e4a48f3458b771ffdeac29f04e9088b7b5c0d27d3359edd7ca94e2",
    "4ef28ae9986d2a6baf53c28302287954b7549f45c9dfcc2663c9661acb7ea27e",
    "1e65071160a84193685049f41b52eb64ea5993d4a9baa66493eb5e69ce85224a",
    "8ed373a6ce42759907ce8df6fbd5c73afd83a498f53c2603a3777f2886607bf3",
];
const JUST: [&str; 6] = [
    "9df686febfbaa183caf9cfe64e49fed99a7d16a25849c6e6f18a183121ebf698",
    "100d89d64a22d1fc34c715bf9cee382d651126768113c04e17a818e9b24d0091",
    "0e4bb5ab8133b3c47e3381b9b3b680916cc0e6e3ce6de4bb5e01cd82690041b8",
    "14052ca517eebf81fc765f8bfc2b24c88d5ff7349f618ddad4e043dc78c3c02a",
    "eafd2d40995e624733d915034ee1ef3f9a0be5044ccf49ef12c33fc738e1fd74",
    "8069ac8f58a52d4fc33e3b9ed46991ad38ee091c0499c2494cbc91b42d6d6962",
];
pub(crate) fn bundle(id: &str) -> Option<serde_json::Value> {
    let pins = [("make", MAKE), ("just", JUST), ("nginx", NGINX)]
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
