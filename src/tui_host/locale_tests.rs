use crate::config::Config;
use shellboy_protocol::startup::UiLanguage;

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn locale_subprocess_fixture() {
    if std::env::var_os("SHELLBOY_TEST_LOCALE").is_some() {
        assert_eq!(Config::parse("").unwrap().ui.language, UiLanguage::En);
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[test]
fn language_configuration_is_strict_and_locale_independent() {
    for locale in ["ja_JP.UTF-8", "en_US.UTF-8", "C"] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tui_host::locale_tests::locale_subprocess_fixture",
            ])
            .env("SHELLBOY_TEST_LOCALE", "1")
            .env("LANG", locale)
            .env("LC_ALL", locale)
            .output()
            .unwrap();
        // Keep the nested harness summary out of the parent's test output;
        // the CI timing runner counts one summary per executable.
        assert!(
            output.status.success(),
            "locale {locale}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(Config::parse("").unwrap().ui.language, UiLanguage::En);
    assert_eq!(
        Config::parse("[ui]\nlanguage='ja'").unwrap().ui.language,
        UiLanguage::Ja
    );
    assert_eq!(
        Config::parse("[ui]\nlanguage='en'").unwrap().ui.language,
        UiLanguage::En
    );
    assert!(Config::parse("[ui]\nlanguage='fr'").is_err());
}
