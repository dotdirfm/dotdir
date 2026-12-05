use anyhow::{Result, bail, ensure};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Codec {
    encoding: &'static Encoding,
    bom: bool,
}
impl serde::Serialize for Codec {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&(self.encoding.name(), self.bom), s)
    }
}
impl<'de> serde::Deserialize<'de> for Codec {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (label, bom): (String, bool) = serde::Deserialize::deserialize(d)?;
        let encoding = Encoding::for_label_no_replacement(label.as_bytes())
            .ok_or_else(|| serde::de::Error::custom("unknown draft encoding"))?;
        Ok(Self { encoding, bom })
    }
}
impl Default for Codec {
    fn default() -> Self {
        Self {
            encoding: UTF_8,
            bom: false,
        }
    }
}
impl Codec {
    pub fn named(name: &str) -> Result<Self> {
        let key = name.to_ascii_lowercase().replace(['-', '_'], "");
        let label = match key.as_str() {
            "utf8bom" => "utf-8".into(),
            "utf16" | "utf16le" => "utf-16le".into(),
            "utf16be" => "utf-16be".into(),
            "latin1" | "iso88591" => "windows-1252".into(),
            k if k.starts_with("windows") => format!("windows-{}", &k[7..]),
            _ => name.to_owned(),
        };
        let Some(encoding) = Encoding::for_label_no_replacement(label.as_bytes()) else {
            bail!("Unsupported encoding: {name}")
        };
        Ok(Self {
            encoding,
            bom: key == "utf8bom" || encoding == UTF_16LE || encoding == UTF_16BE,
        })
    }
    pub fn name(self) -> String {
        if self.encoding == UTF_8 && self.bom {
            return "utf8bom".into();
        }
        self.encoding.name().to_ascii_lowercase().replace('-', "")
    }
    pub fn detect(bytes: &[u8], fallback: Self) -> Self {
        if let Some((encoding, _)) = Encoding::for_bom(bytes) {
            Self {
                encoding,
                bom: true,
            }
        } else {
            Self {
                bom: false,
                ..fallback
            }
        }
    }
    pub fn decode(self, bytes: &[u8]) -> Result<String> {
        self.encoding
            .decode_without_bom_handling_and_without_replacement(match Encoding::for_bom(bytes) {
                Some((e, n)) if e == self.encoding => &bytes[n..],
                _ => bytes,
            })
            .map(|s| s.into_owned())
            .ok_or_else(|| anyhow::anyhow!("Invalid {} text", self.name()))
    }
    pub fn encode(self, text: &str) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        if self.encoding == UTF_16LE || self.encoding == UTF_16BE {
            for word in self
                .bom
                .then_some(0xfeff)
                .into_iter()
                .chain(text.encode_utf16())
            {
                out.extend(if self.encoding == UTF_16LE {
                    word.to_le_bytes()
                } else {
                    word.to_be_bytes()
                });
            }
        } else {
            if self.bom {
                out.extend([0xef, 0xbb, 0xbf]);
            }
            let (bytes, _, loss) = self.encoding.encode(text);
            ensure!(!loss, "Some characters cannot be saved as {}", self.name());
            out.extend_from_slice(&bytes);
        }
        Ok(out)
    }
}
#[test]
fn round_trip() {
    for (name, bytes) in [
        ("utf8bom", vec![239, 187, 191, 195, 169]),
        ("windows1252", vec![233]),
        ("utf16be", vec![254, 255, 0, 233]),
    ] {
        let c = Codec::named(name).unwrap();
        assert_eq!(c.encode("é").unwrap(), bytes);
        assert_eq!(c.decode(&bytes).unwrap(), "é");
    }
    assert!(Codec::named("unknown").is_err());
    assert!(Codec::named("windows1252").unwrap().encode("猫").is_err());
}
