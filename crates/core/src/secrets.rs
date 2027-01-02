//! What must not lie around in a list of copied things: access keys, tokens, private keys. Only what is unmistakable;
//! a missing entry in the list annoys more than one that nobody looks at.
use std::ops::Range;

/// How a key begins, and how long it is at least. Services give theirs a beginning of their own so that they can be found.
const KEYS: [(&str, usize); 25] = [
    ("ghp_", 40),
    ("gho_", 40),
    ("ghu_", 40),
    ("ghs_", 40),
    ("ghr_", 40),
    ("github_pat_", 50),
    ("glpat-", 26),
    ("sk_live_", 24),
    ("sk_test_", 24),
    ("rk_live_", 24),
    ("rk_test_", 24),
    ("whsec_", 32),
    ("sk-", 32),
    ("xoxa-", 24),
    ("xoxb-", 24),
    ("xoxp-", 24),
    ("xoxr-", 24),
    ("xoxs-", 24),
    ("xapp-", 24),
    ("hf_", 30),
    ("npm_", 36),
    ("pypi-", 50),
    ("AIza", 39),
    ("AQ.", 40),
    ("AGE-SECRET-KEY-1", 60),
];
/// The last words of a name that is given to a secret.
const NAMES: [&str; 14] =
    ["password", "passwd", "passphrase", "secret", "secretkey", "apikey", "accesskey", "privatekey", "accesskeyid", "accesstoken", "authtoken", "refreshtoken", "apitoken", "bottoken"];

/// Is this text a secret, or is there one in it?
pub fn looks_secret(text: &str) -> bool {
    let head = text.char_indices().nth(20_000).map_or(text, |(i, _)| &text[..i]).trim();
    // An address may have something of the kind in it, and is still an address, unless it lets in whoever has it.
    let (addresses, words): (Vec<&str>, Vec<&str>) = head.split_whitespace().partition(|w| w.contains("://"));
    private_key(head)
        || addresses.into_iter().any(lets_in)
        || words.into_iter().flat_map(|w| w.split(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c)))).any(key)
        || bearer(head)
        || given(head)
}

/// An address with a password in front of its server: `postgres://name:password@server/…`.
fn lets_in(address: &str) -> bool {
    let Some((_, rest)) = address.split_once("://") else { return false };
    let server = rest.split(['/', '?', '#']).next().unwrap_or("");
    server.rsplit_once('@').and_then(|(who, _)| who.split_once(':')).is_some_and(|(_, password)| chosen(password))
}
/// Whether this can be a password, and not only where one goes: `<yours>`, `${NAME}` and `read(name)`.
fn chosen(value: &str) -> bool {
    value.len() >= 8 && !value.contains(['<', '(', '{', '[', '$']) && !value.contains(char::is_whitespace) && mixed(value, 1)
}

/// The beginning of a private key, with something behind it. A certificate or other parts can come before it.
fn private_key(t: &str) -> bool {
    let key = |part: &str| part.split_once("PRIVATE KEY").is_some_and(|(kind, rest)| kind.len() < 24 && rest.chars().filter(char::is_ascii_alphanumeric).nth(63).is_some());
    t.split("-----BEGIN ").skip(1).any(key)
}

/// Letters with digits among them, and not the same few over and over, as in an example.
fn mixed(s: &str, digits: usize) -> bool {
    let mut seen = [false; 128];
    s.bytes().filter(u8::is_ascii).for_each(|b| seen[b as usize] = true);
    s.bytes().filter(u8::is_ascii_digit).count() >= digits && s.bytes().any(|b| b.is_ascii_alphabetic()) && seen.iter().filter(|s| **s).count() >= 6
}

fn key(w: &str) -> bool {
    let w = w.trim_end_matches('.');
    // Something else also begins with these: names of styles in web pages.
    let known = |(start, least): &(&str, usize)| w.len() >= *least && w.strip_prefix(start).is_some_and(|rest| mixed(rest, if *start == "sk-" { 3 } else { 1 }));
    let cloud = w.len() == 20 && (w.starts_with("AKIA") || w.starts_with("ASIA")) && w.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    // Two parts in base64 that begin with `{"`, and a signature.
    let signed = w.len() >= 60 && w.starts_with("eyJ") && w.split('.').count() == 3 && w.split('.').nth(1).is_some_and(|p| p.starts_with("eyJ"));
    KEYS.iter().any(known) || cloud || signed
}

/// What a program sends along to be let in.
fn bearer(t: &str) -> bool {
    let word = |i: usize| t[i + 7..].split(|c: char| c.is_whitespace() || "\"'`".contains(c)).next().unwrap_or("");
    // The first one may only be a word in the sentence before.
    t.to_ascii_lowercase().match_indices("bearer ").any(|(i, _)| word(i).len() >= 20 && mixed(word(i), 1))
}

/// One line that gives a secret its value: `DB_PASSWORD=…`, `"apiKey": "…"`, `$env:API_KEY = "…"`.
fn given(t: &str) -> bool {
    if t.lines().count() != 1 {
        return false;
    }
    // What the shells put in front of the name.
    let shell = ["export ", "set ", "$env:"].iter().find(|s| t.get(..s.len()).is_some_and(|b| b.eq_ignore_ascii_case(s)));
    let t = t[shell.map_or(0, |s| s.len())..].trim_end_matches([',', ';']);
    let Some((name, value)) = t.split_once(['=', ':']) else { return false };
    let quotes = |c: char| c.is_whitespace() || "\"'`".contains(c);
    let (name, value) = (name.trim_matches(quotes), value.trim_matches(quotes));
    if name.len() > 60 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)) {
        return false;
    }
    let name = name.replace(['_', '-', '.'], "").to_ascii_lowercase();
    NAMES.iter().any(|n| name.ends_with(n)) && chosen(value)
}

/// Where in the text the secrets are, for whoever has to cut them out before somebody else reads it. This looks harder than
/// `looks_secret`: one word too many that is covered does no harm here. If there seems to be one in a line and nobody knows where,
/// all of the line is given.
pub fn parts(text: &str) -> Vec<Range<usize>> {
    if text.contains("-----BEGIN ") && text.contains("PRIVATE KEY") {
        return std::iter::once(0..text.len()).collect();
    }
    let mut out = vec![];
    let mut from = 0;
    for l in text.split_inclusive('\n') {
        let line = l.trim_end_matches(['\n', '\r']);
        let mut found = vec![];
        for look in [keys, in_addresses, named, sent_along, after_options, random] {
            found.extend(look(line));
        }
        found.retain(|r: &Range<usize>| !r.is_empty());
        let found = merged(found);
        if unclear(line, &found) {
            out.push(from..from + line.len());
        } else {
            out.extend(found.into_iter().map(|r| from + r.start..from + r.end));
        }
        from += l.len();
    }
    out
}
fn merged(mut all: Vec<Range<usize>>) -> Vec<Range<usize>> {
    all.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = vec![];
    for r in all {
        match out.last_mut().filter(|o| o.end >= r.start) {
            Some(o) => o.end = o.end.max(r.end),
            None => out.push(r),
        }
    }
    out
}
/// Whether there is still a secret next to those that were found.
fn unclear(line: &str, found: &[Range<usize>]) -> bool {
    let (mut rest, mut from) = (String::new(), 0);
    for r in found {
        rest.push_str(&line[from..r.start]);
        rest.push('…');
        from = r.end;
    }
    rest.push_str(&line[from..]);
    if looks_secret(&rest) {
        return true;
    }
    let low = rest.to_ascii_lowercase();
    // Here it stands without a name in front of it.
    let bare = ["password-stdin", "securestring", "net use ", "net user ", "cmdkey "].iter().any(|w| low.contains(w));
    let word = |w: &str| ["password", "passwd", "passphrase"].contains(&w);
    bare || found.is_empty() && !low.contains(['$', '%']) && low.split(|c: char| c.is_whitespace() || "\"'`:=".contains(c)).any(word)
}
/// The words between those signs, and where they are.
fn pieces(text: &str, ends: impl Fn(char) -> bool) -> Vec<(usize, &str)> {
    let (mut out, mut from) = (vec![], None);
    for (i, c) in text.char_indices() {
        match (ends(c), from) {
            (true, Some(f)) => {
                out.push((f, &text[f..i]));
                from = None;
            }
            (false, None) => from = Some(i),
            _ => {}
        }
    }
    out.extend(from.map(|f| (f, &text[f..])));
    out
}
fn at((from, w): (usize, &str)) -> Range<usize> {
    from..from + w.len()
}
fn blank(c: char) -> bool {
    c.is_whitespace() || "\"'`".contains(c)
}
/// What only stands for a value: `$NAME`, `%NAME%`, `<yours>`, `{{name}}`.
fn stands_in(value: &str) -> bool {
    value.starts_with(['$', '<', '{', '(', '[']) || value.len() > 2 && value.starts_with('%') && value.ends_with('%') || value.starts_with("process.env")
}
fn keys(t: &str) -> Vec<Range<usize>> {
    pieces(t, |c| !(c.is_ascii_alphanumeric() || "-_.".contains(c))).into_iter().filter(|p| key(p.1)).map(at).collect()
}
/// Passwords in front of a server: `postgres://name:password@server`.
fn in_addresses(t: &str) -> Vec<Range<usize>> {
    let one = |(from, w): (usize, &str)| {
        let start = w.find("://")? + 3;
        let server = &w[start..start + w[start..].find(['/', '?', '#']).unwrap_or(w.len() - start)];
        // One with a sign in it that ends the server is not where it should be, but nobody is to read it.
        let end = server.rfind('@').or_else(|| w[start..].rfind('@'))?;
        let colon = w[start..start + end].find(':')? + 1;
        let value = &w[start + colon..start + end];
        (!stands_in(value)).then(|| from + start + colon..from + start + end)
    };
    pieces(t, blank).into_iter().filter_map(one).collect()
}
/// A name that is given to a secret, and how its value goes on: `DB_PASSWORD=…`, `--token …`, `"apiKey": "…"`, `/pass:…`.
fn named(t: &str) -> Vec<Range<usize>> {
    const MORE: [&str; 7] = ["token", "pwd", "pass", "credential", "credentials", "signature", "connectionstring"];
    let mut out = vec![];
    for (from, w) in pieces(t, |c| !(c.is_ascii_alphanumeric() || "_-.".contains(c))) {
        let name = w.replace(['_', '-', '.'], "").to_ascii_lowercase();
        let all = name.ends_with("authorization");
        if !all && !NAMES.iter().chain(&MORE).any(|n| name.ends_with(n)) {
            continue;
        }
        let rest = &t[from + w.len()..];
        // The name may be in quotes of its own.
        let after = rest.trim_start_matches(blank);
        let Some(value) = after.strip_prefix(['=', ':']).or_else(|| {
            let option = w.starts_with('-') || t[..from].trim_end().to_ascii_lowercase().ends_with("setx");
            (option && rest.starts_with(char::is_whitespace)).then(|| rest.trim_start())
        }) else {
            continue;
        };
        let value = value.trim_start();
        let quote = value.chars().next().filter(|c| "\"'`".contains(*c));
        let value = &value[quote.map_or(0, char::len_utf8)..];
        let end = match quote {
            Some(q) => value.find(q),
            None if all => value.find(['"', '\'', '`']),
            None => value.char_indices().find(|(i, c)| blank(*c) || ";&|,".contains(*c) && ends(&value[i + 1..])).map(|(i, _)| i),
        };
        let value = &value[..end.unwrap_or(value.len())];
        if !stands_in(value) && !(w.starts_with('-') && value.starts_with('-')) {
            let at = value.as_ptr() as usize - t.as_ptr() as usize;
            out.push(at..at + value.len());
        }
    }
    out
}
/// Whether something else begins here, as in `Password=a;Server=b`, or the sign before was a part of the value.
fn ends(rest: &str) -> bool {
    let word = rest.trim_start();
    let n = word.find(|c: char| !(c.is_ascii_alphanumeric() || "_-. ".contains(c))).unwrap_or(word.len());
    rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || "&|\"'".contains(c)) || n > 0 && word[n..].starts_with(['=', ':'])
}
/// `Bearer …` and `Basic …`, as a program sends them along.
fn sent_along(t: &str) -> Vec<Range<usize>> {
    let all = pieces(t, blank);
    let word = |w: &str| ["bearer", "basic"].contains(&w.to_ascii_lowercase().as_str());
    all.windows(2).filter(|w| word(w[0].1) && w[1].1.len() >= 8 && !stands_in(w[1].1)).map(|w| at(w[1])).collect()
}
/// Options that mean a password only to one program: `mysql -psecret`, `sshpass -p secret`, `curl -u name:secret`.
fn after_options(t: &str) -> Vec<Range<usize>> {
    let all = pieces(t, blank);
    let has = |names: &[&str]| all.iter().any(|(_, w)| names.contains(&crate::steps::stem(w).as_str()));
    let (joined, apart) = (has(&["mysql", "mysqldump", "mysqladmin", "mariadb", "7z", "7za"]), has(&["sshpass", "login"]));
    let mut out = vec![];
    for (i, (from, w)) in all.iter().enumerate() {
        let next = all.get(i + 1).filter(|n| !n.1.starts_with('-') && !stands_in(n.1));
        match *w {
            "-u" | "-U" | "--user" | "--proxy-user" => out.extend(next.and_then(|(at, n)| {
                let value = &n[n.find(':')? + 1..];
                // A user and a group are numbers.
                (!n.contains("://") && !stands_in(value) && !value.bytes().all(|b| b.is_ascii_digit())).then(|| at + n.len() - value.len()..at + n.len())
            })),
            "-pw" => out.extend(next.map(|n| at(*n))),
            "-p" if apart => out.extend(next.map(|n| at(*n))),
            _ if joined && w.len() > 2 && w.starts_with("-p") && !stands_in(&w[2..]) => out.push(from + 2..from + w.len()),
            _ => {}
        }
    }
    out
}
/// Long words nobody has thought of, whoever gave them away.
fn random(t: &str) -> Vec<Range<usize>> {
    let strong = |w: &str| {
        let digits = w.bytes().filter(u8::is_ascii_digit).count();
        w.len() >= 20 && digits >= 3 && w.len() - digits >= 3 && mixed(w, 3)
    };
    let one = |p: &(usize, &str)| pieces(p.1, |c| !c.is_ascii_alphanumeric()).iter().any(|w| strong(w.1));
    pieces(t, |c| !(c.is_ascii_alphanumeric() || "_+/-=".contains(c)))
        .into_iter()
        .filter(one)
        .flat_map(|(from, w)| {
            // The name in front of it may be read.
            let skip = w.trim_end_matches('=').rfind('=').map_or(0, |i| i + 1);
            Some(from + skip..from + w.len()).filter(|r| strong(t[r.clone()].trim_end_matches('=')) || one(&(0, &t[r.clone()])))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Put together here, so that nobody who searches the source for lost keys is alarmed.
    fn made(start: &str, n: usize) -> String {
        start.to_string() + &"a7Kq2Zx9Lm4Tb8Wd1Rf6".repeat(6)[..n]
    }
    #[test]
    fn leaves_out_keys() {
        let signed = format!("{}.{}.{}", made("eyJ", 20), made("eyJ", 30), made("", 43));
        for t in [
            made("ghp_", 36),
            made("github_pat_", 82),
            made("sk-proj-", 48),
            made("sk_live_", 24),
            made("xoxb-", 40),
            made("AIza", 35),
            made("AQ.Ab8", 47),
            made("sk-ant-api03-", 90),
            format!("{}IOSFODNN7ABCDEFG", "AKIA"),
            format!("  {signed}\n"),
            format!("Authorization: Bearer {}", made("", 32)),
            format!("curl https://a.example/v1 -H 'authorization: bearer {}'", made("", 32)),
            format!("Here is the token, mind it: {}.", made("glpat-", 20)),
            format!("SERVICE_KEY=\"{}\"\nPORT=80", made("sk-", 48)),
            "DB_PASSWORD=hunter2hunter2".into(),
            "export CLIENT_SECRET='9f8e7d6c5b4a'".into(),
            "\"apiKey\": \"abcd1234efgh\",".into(),
            "$env:API_KEY = \"abcd1234efgh\"".into(),
            "$Env:DB_PASSWORD='hunter2hunter2'".into(),
            "set API_KEY=abcd1234efgh".into(),
            "set \"API_KEY=abcd1234efgh\"".into(),
            format!("Send the bearer token along, as in\nAuthorization: Bearer {}", made("", 32)),
            "password: Summer2026!".into(),
            "postgres://app:7hQ2xLm9Tz@db.example/shop".into(),
            "DATABASE_URL=\"mongodb+srv://app:7hQ2xLm9%40z@db.example/shop?w=1\"\nPORT=80".into(),
            "git clone https://deploy:7hQ2xLm9Tz@git.example/team/site.git".into(),
            "redis://:7hQ2xLm9Tz@cache.example:6379".into(),
            format!("-----BEGIN OPENSSH {} KEY-----\n{}\n", "PRIVATE", made("b3Bl", 100)),
            // Behind something that may be seen: its parameters, or the certificate.
            format!("-----BEGIN EC PARAMETERS-----\nBggqhkjOPQMBBw==\n-----END EC PARAMETERS-----\n-----BEGIN EC {} KEY-----\n{}\n", "PRIVATE", made("MHcC", 100)),
            format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n-----BEGIN {} KEY-----\n{}\n", made("MIID", 100), "PRIVATE", made("MIIE", 100)),
        ] {
            assert!(looks_secret(&t), "{t}");
        }
    }
    #[test]
    fn keeps_everything_else() {
        let link = format!("https://a.example/map?key={}", made("AIza", 35));
        for t in [
            "",
            "Hello, this is an ordinary message with a few words in it",
            "be6c3218a0d94c1f7be2239f4d5a6b7c8d9e0f12",
            "https://a.example/owner/repo/commit/be6c3218a0d94c1f7be2239f4d5a6b7c8d9e0f12",
            &link,
            "https://a.example/reset?password=1&next=token",
            "ssh://git@a.example/owner/repo2024.git",
            "https://a.example:8443/@someone2024",
            "https://a.example/go?to=x://name:abcd1234efgh@b",
            "postgres://user:password@localhost/shop",
            "postgres://app:${DB_PASS_2024}@db.example/shop",
            "postgres://app:<password-1234>@db.example/shop",
            "550e8400-e29b-41d4-a716-446655440000",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  smooth.exe",
            "DE89 3704 0044 0532 0130 00",
            "someone@mail.example",
            r"C:\Users\Someone\Documents\password manager.docx",
            "sk-loading-spinner-container-2-wrapper",
            "sk-short",
            "ghp_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx1",
            "The password: ask Eva, she wrote it down in 2024",
            "Wi-Fi password: welcome2026",
            "Password: required",
            "let token = get_token();",
            "API_KEY=<your-key-1234>",
            "API_KEY=${MY_KEY_123}",
            "apiKey: process.env.API_KEY",
            "password: string;",
            "const password = await read(\"field1\");",
            "PASSWORD_RESET_DAYS=30",
            "$env:API_KEY = $env:OTHER_KEY_2",
            "set PATH=C:\\Tools2\\bin",
            "Set the password: it is on the note from 2024",
            "next_page_token=abcd1234efgh",
            "a bearer of bad news from 1914-1918, he said",
            "-----BEGIN CERTIFICATE-----\nMIIDdzCCAl+gAwIBAgIEAgAAuTANBgkqhkiG9w0BAQUFADBaMQswCQYDVQQGEwJJ\n-----END CERTIFICATE-----",
            "The file begins with -----BEGIN PRIVATE KEY----- and ends with -----END PRIVATE KEY-----.",
        ] {
            assert!(!looks_secret(t), "{t}");
        }
    }
    #[test]
    fn a_book_is_read_only_at_its_beginning() {
        let far = "ż ".repeat(20_000) + &made("ghp_", 36);
        assert!(!looks_secret(&far));
    }
    /// The same with every secret cut out.
    fn cut(t: &str) -> String {
        let mut out = t.to_string();
        parts(t).into_iter().rev().for_each(|r| out.replace_range(r, "#"));
        out
    }
    #[test]
    fn a_secret_is_cut_out_where_it_is() {
        let (token, word) = (made("ghp_", 36), made("", 30));
        for (t, left) in [
            (format!("login --with {token} now"), "login --with # now".to_string()),
            ("npm start -- --password hunter2 --port 3000".into(), "npm start -- --password # --port 3000".into()),
            ("npm start --db-password='a b;c' --port 3000".into(), "npm start --db-password='#' --port 3000".into()),
            ("$env:API_KEY = \"abc\"; npm start".into(), "$env:API_KEY = \"#\"; npm start".into()),
            ("set PASSWORD=ab;cd&& node .".into(), "set PASSWORD=#&& node .".into()),
            ("sqlcmd \"Server=db;Password=x1;Database=shop\"".into(), "sqlcmd \"Server=db;Password=#;Database=shop\"".into()),
            ("setx API_KEY abc".into(), "setx API_KEY #".into()),
            ("DATABASE_URL=postgres://app:short@db.example/shop node .".into(), "DATABASE_URL=postgres://app:#@db.example/shop node .".into()),
            ("https://a.example/hook?token=abc&x=1".into(), "https://a.example/hook?token=#&x=1".into()),
            ("curl -H 'X-Api-Key: abc' localhost".into(), "curl -H 'X-Api-Key: #' localhost".into()),
            ("curl -H \"Authorization: Bearer abc def\" localhost".into(), "curl -H \"Authorization: #\" localhost".into()),
            ("curl -u bob:abc localhost:80".into(), "curl -u bob:# localhost:80".into()),
            ("mysql -uroot -pabc shop".into(), "mysql -uroot -p# shop".into()),
            ("plink -pw abc host".into(), "plink -pw # host".into()),
            (format!("tunnel run {word}"), "tunnel run #".into()),
            (format!("tunnel run --id={word} a"), "tunnel run --id=# a".into()),
            (format!("a {token} b {word}"), "a # b #".into()),
        ] {
            assert_eq!(cut(&t), left, "{t}");
        }
    }
    #[test]
    fn a_line_with_a_secret_nobody_can_find_is_cut_out_as_a_whole() {
        for t in ["echo hunter2 | docker login --password-stdin", "net use z: \\\\server\\share hunter2", "ConvertTo-SecureString hunter2 -AsPlainText", "tool my password is hunter2"] {
            assert_eq!(cut(t), "#", "{t}");
            assert_eq!(cut(&format!("npm i\r\n{t}\nnpm start")), "npm i\r\n#\nnpm start");
        }
        assert_eq!(cut(&format!("-----BEGIN {} KEY-----\nabc", "PRIVATE")), "#");
    }
    #[test]
    fn a_command_without_a_secret_stays_as_it_is() {
        for t in [
            "",
            "npm run dev -- --port 3000",
            "php artisan serve --host=127.0.0.1",
            "docker run -u 1000:1000 -p 8080:80 web",
            "npm start --token $env:TOKEN",
            "tool --password %DB_PASSWORD% --port 1",
            "https://git.example/team/a-rather-long-project-name-2024/tree/main",
            "localhost:8000/admin",
            r"C:\Work\password-manager\app.exe",
            r"cd C:\Users\bob\Documents\2024\shop",
            "pass through 3",
            "żółć ‹1›",
        ] {
            assert!(parts(t).is_empty(), "{t}: {}", cut(t));
        }
        let all = "ż ghp_ password=ż;ż token: \"ż";
        parts(all).into_iter().for_each(|r| assert!(all.get(r).is_some()));
    }
    #[test]
    fn whatever_looks_like_a_secret_is_cut_out() {
        for t in [made("ghp_", 36), "DB_PASSWORD=hunter2hunter2".into(), "password: Summer2026!".into(), "redis://:7hQ2xLm9Tz@cache.example:6379".into(), format!("x: bearer {}", made("", 32))] {
            assert!(looks_secret(&t) && !looks_secret(&cut(&t)), "{t}: {}", cut(&t));
        }
    }
}
