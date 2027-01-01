//! RÚV's sign-in, as both systems' web views use it.

pub const HOST: &str = "www.ruv.is";
/// A page with nothing on it but the answer, on the host the requests have to come from.
pub const HOME: &str = "https://www.ruv.is/auth/is-authenticated";
pub const SIGN_IN: &str = "https://www.ruv.is/auth/login?returnTo=https%3A%2F%2Fwww.ruv.is%2Fauth%2Fis-authenticated";
pub const SIGN_OUT: &str = "https://www.ruv.is/auth/logout?returnTo=https%3A%2F%2Fwww.ruv.is%2Fauth%2Fis-authenticated";

pub const IS_SIGNED_IN: &str = "
    const r = await fetch('/auth/is-authenticated', { cache: 'no-store' });
    return (await r.json()).isAuthenticated === true ? 'yes' : 'no';";
pub const GET_ADDRESS: &str = "
    const r = await fetch('/auth/get-url', {
        method: 'POST',
        headers: { 'Content-type': 'application/json' },
        body: JSON.stringify({ url }),
    });
    if (r.status === 401) return '';
    return (await r.json()).tokenized_url || '';";

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    SignedIn(bool),
    /// The viewer's own address for `url`; `None` when RÚV wants a sign-in first.
    Address { url: String, own: Option<String> },
    /// RÚV couldn't be reached to ask for `url`.
    Unreachable { url: String },
}
