//! F11 uses one leading filter. Only the remaining words go to a registry.
use super::Provider;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Filter {
    #[default]
    All,
    Source(Provider),
    Installed,
    Updates,
    Builtin,
    Enabled,
    Disabled,
    Unavailable(String),
}

impl Filter {
    pub const LOCAL: [Self; 5] = [
        Self::Installed,
        Self::Updates,
        Self::Builtin,
        Self::Enabled,
        Self::Disabled,
    ];

    pub fn token(&self) -> String {
        match self {
            Self::All => "",
            Self::Source(Provider::OpenVsx) => "@source:openvsx",
            Self::Source(Provider::DotDir) => "@source:dotdir",
            Self::Source(Provider::Zed) => "@source:zed",
            Self::Source(Provider::Collection { owner, .. }) => return format!("@source:{owner}"),
            Self::Installed => "@installed",
            Self::Updates => "@updates",
            Self::Builtin => "@builtin",
            Self::Enabled => "@enabled",
            Self::Disabled => "@disabled",
            Self::Unavailable(token) => token,
        }
        .into()
    }

    pub fn parse<'a>(input: &'a str, providers: &[Provider]) -> (Self, &'a str) {
        let input = input.trim();
        if !input.starts_with('@') {
            return (Self::All, input);
        }
        let (token, words) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
        // Never send an unfinished or unavailable selector to a public registry.
        let filter = Self::LOCAL
            .into_iter()
            .chain(providers.iter().cloned().map(Self::Source))
            .find(|f| f.token().eq_ignore_ascii_case(token))
            .unwrap_or_else(|| Self::Unavailable(token.to_owned()));
        (filter, words.trim())
    }

    pub fn input(&self, query: &str) -> String {
        if self == &Self::All {
            query.to_string()
        } else {
            format!("{} {query}", self.token())
        }
    }

    pub fn local(&self) -> bool {
        Self::LOCAL.contains(self)
    }

    pub fn matches_local(&self, builtin: bool, enabled: bool, update: bool) -> bool {
        match self {
            Self::Installed => true,
            Self::Updates => update,
            Self::Builtin => builtin,
            Self::Enabled => enabled,
            Self::Disabled => !enabled,
            _ => false,
        }
    }

    pub fn label(&self, updates: usize) -> String {
        match self {
            Self::All => crate::tr!("marketplace-all-subtitle"),
            Self::Source(provider) => provider.label(),
            Self::Installed => crate::tr!("marketplace-render-marketplace-installed"),
            Self::Updates => crate::tr!(
                "marketplace-render-marketplace-updates-available",
                count = updates
            ),
            Self::Builtin => crate::tr!("marketplace-render-marketplace-bundled"),
            Self::Enabled => crate::tr!("marketplace-filter-enabled"),
            Self::Disabled => crate::tr!("marketplace-filter-disabled"),
            Self::Unavailable(_) => crate::tr!("marketplace-filter-unavailable"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filter_choices_round_trip_without_changing_the_words() {
        let providers = [
            Provider::OpenVsx,
            Provider::DotDir,
            Provider::Zed,
            Provider::Collection {
                owner: "demo.list".into(),
                ids: vec!["a.b".into()],
            },
        ];
        for f in Filter::LOCAL
            .into_iter()
            .chain(providers.iter().cloned().map(Filter::Source))
            .chain([Filter::All])
        {
            for query in ["", "Biome (Zed)", "Rust  工具"] {
                assert_eq!(
                    Filter::parse(&f.input(query), &providers),
                    (f.clone(), query)
                );
            }
        }
        assert_eq!(
            Filter::parse("  @SOURCE:DOTDIR  biome  ", &providers),
            (Filter::Source(Provider::DotDir), "biome")
        );
        assert_eq!(Filter::parse("biome", &providers), (Filter::All, "biome"));
    }

    #[test]
    fn incomplete_or_disallowed_filters_do_not_become_public_searches() {
        for input in [
            "@",
            "@ins",
            "@source:zed private",
            "@source:missing.foo query",
        ] {
            assert!(matches!(
                Filter::parse(input, &[Provider::OpenVsx]).0,
                Filter::Unavailable(_)
            ));
        }
        assert_eq!(
            Filter::parse("@installed  abc", &[]),
            (Filter::Installed, "abc")
        );
    }

    #[test]
    fn filters_distinguish_installed_packages() {
        let matches = |builtin, enabled, update| {
            Filter::LOCAL
                .into_iter()
                .filter(|f| f.matches_local(builtin, enabled, update))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            matches(true, true, false),
            [Filter::Installed, Filter::Builtin, Filter::Enabled]
        );
        assert_eq!(
            matches(false, false, true),
            [Filter::Installed, Filter::Updates, Filter::Disabled]
        );
    }
}
