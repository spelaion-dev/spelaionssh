use std::fmt;

/// A secret (password, passphrase…). Never printed: `Debug` and `Display` show `***`.
/// Using it requires asking explicitly with [`Secret::expose`].
///
/// It is not serializable, on purpose: a secret never crosses to a file, a log or the page.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_prints_the_value() {
        let s = Secret::new("hunter2");
        assert_eq!(format!("{s:?} {s}"), "*** ***");
        assert_eq!(s.expose(), "hunter2");
    }

    /// Picks the inherent method when `T` is serializable, and the trait's otherwise.
    struct Probe<T>(std::marker::PhantomData<T>);

    trait Otherwise {
        fn serializable(&self) -> bool {
            false
        }
    }

    impl<T> Otherwise for Probe<T> {}

    impl<T: serde::Serialize> Probe<T> {
        fn serializable(&self) -> bool {
            true
        }
    }

    /// Nothing can write a secret to a file, a log or the page through serde: this crate does
    /// not depend on serde, and only it could implement `Serialize` for `Secret`.
    #[test]
    fn cannot_be_serialized() {
        // The probe tells a serializable type apart.
        assert!(Probe::<String>(std::marker::PhantomData).serializable());
        assert!(!Probe::<Secret>(std::marker::PhantomData).serializable());
        assert!(!Probe::<Option<Secret>>(std::marker::PhantomData).serializable());
    }
}
