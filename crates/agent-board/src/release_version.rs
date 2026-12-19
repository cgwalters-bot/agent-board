//! The plain numeric version syntax used by agent-board releases.

pub(crate) type Version = (u64, u64, u64);

pub(crate) fn parse(s: &str) -> Option<Version> {
    let mut parts = s.split('.');
    let mut next = || {
        let p = parts.next()?;
        let valid = !p.is_empty()
            && p.bytes().all(|b| b.is_ascii_digit())
            && (p == "0" || !p.starts_with('0'));
        if valid { p.parse().ok() } else { None }
    };
    let v = (next()?, next()?, next()?);
    parts.next().is_none().then_some(v)
}
