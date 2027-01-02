//! Every parser gets damaged versions of what it expects. None may panic or run for long: what
//! they read comes from the network, from other programs and from people.
use smooth_core::date::Date;
use smooth_core::*;

/// Small and repeatable (xorshift).
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn damage(seed: &str, d: &mut Dice) -> String {
    const BITS: &[&str] = &["€", "ż", "😀", "\u{0}", "\u{301}", "-", "9999999999999999999", "\"", ":", ";", "=", ",", "\n", "", " ", "0", "{", "[", "(", "^", "e", "."];
    let mut c: Vec<char> = seed.chars().collect();
    for _ in 0..1 + d.roll(4) {
        let at = d.roll(c.len() + 1);
        match d.roll(4) {
            0 => c.truncate(at),
            1 if at < c.len() => drop(c.remove(at)),
            2 if at < c.len() => {
                let to = (at + d.roll(12)).min(c.len());
                let piece: Vec<char> = c[at..to].to_vec();
                c.splice(at..at, piece);
            }
            _ => drop(c.splice(at..at, BITS[d.roll(BITS.len())].chars())),
        }
    }
    c.into_iter().collect()
}

fn feed(seeds: &[&str], mut f: impl FnMut(&str)) {
    let mut d = Dice(0x9E37_79B9_7F4A_7C15);
    for s in seeds {
        f(s);
        for _ in 0..4000 {
            f(&damage(s, &mut d));
        }
    }
}

#[test]
fn calendars() {
    let (from, to) = (Date::new(2026, 12, 1), Date::new(2027, 2, 1));
    feed(
        &[
            "BEGIN:VEVENT\nUID:a\nSUMMARY:Stand\\, up\nDTSTART;TZID=Europe/Warsaw:20261130T093000\nDTEND:20261130T100000Z\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,-1FR;UNTIL=20270101\nEXDATE:20261225T093000\nEND:VEVENT",
            "BEGIN:VEVENT\nSUMMARY:x\nDTSTART;VALUE=DATE:19900315\nDURATION:P1DT2H\nRRULE:FREQ=MONTHLY;COUNT=400;BYDAY=2TU\nRECURRENCE-ID:20261223T093000\nEND:VEVENT",
            "BEGIN:VEVENT\nDTSTART:20260101\nRRULE:FREQ=DAILY\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:20240229\nRRULE:FREQ=YEARLY\nEND:VEVENT",
            "BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:A\nBEGIN:STANDARD\nDTSTART:16010101T020000\nTZOFFSETFROM:-0400\nTZOFFSETTO:-0500\nRRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=1SU\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:19700308T020000\nTZOFFSETFROM:-0500\nTZOFFSETTO:-0400\nRDATE:20260308T020000\nEND:DAYLIGHT\nEND:VTIMEZONE\nBEGIN:VEVENT\nDTSTART;TZID=\"A\":20261130T093000\nRRULE:FREQ=WEEKLY;UNTIL=20270101T000000Z\nEND:VEVENT",
        ],
        |t| drop(ics::events(t, from, to, &|x| x + 3600)),
    );
}

#[test]
fn bookmarks() {
    feed(
        &[
            r#"{"roots":{"bookmark_bar":{"children":[{"name":"Taxes","url":"https://me:x@www.taxes.gov/a?b#c"},{"name":"Food","children":[{"name":"","url":"HTTP://cake.com/"}]}]},"other":{},"synced":{}}}"#,
        ],
        |t| {
            for b in bookmarks::read(t).unwrap_or_default() {
                assert!(!b.name.is_empty() && !b.site().is_empty() && b.url.to_lowercase().starts_with("http"), "{b:?}");
            }
            drop(bookmarks::find(&bookmarks::together(bookmarks::read(t)), t));
        },
    );
}

#[test]
fn network_answers() {
    feed(&[r#"{"results":[{"name":"London","latitude":51.5,"longitude":-0.1,"country":"UK","admin1":"England"}]}"#], |t| drop(feeds::towns(t, "London")));
    feed(
        &[
            r#"{"current":{"time":"2026-12-24T11:15","temperature_2m":1.5,"apparent_temperature":-2,"relative_humidity_2m":80,"wind_speed_10m":12,"weather_code":3,"is_day":1},"hourly":{"time":["2026-12-24T00:00"],"temperature_2m":[1],"weather_code":[61],"precipitation_probability":[40]},"daily":{"time":["2026-12-24"],"temperature_2m_min":[0],"temperature_2m_max":[4],"weather_code":[0],"sunrise":["2026-12-24T07:40"],"sunset":["2026-12-24T15:29"]}}"#,
        ],
        |t| assert!(feeds::weather(t).is_none_or(|w| w.hours(0).len() <= 7 && w.sun().is_none_or(|s| s.1 < 1440))),
    );
    feed(&[r#"{"current":{"european_aqi":44,"us_aqi":63}}"#], |t| assert!(feeds::air(t).is_none_or(|v| v.iter().all(|v| v.is_finite()))));
    feed(&[r#"<td data-date="2026-12-24" id="c-1" data-level="2"></td><tool-tip for="c-1">13 contributions on December 24th.</tool-tip>"#], |t| drop(feeds::contributions(t)));
    feed(&["\"libraryfolders\"\n{\n \"0\"\n {\n  \"path\"\t\t\"C:\\\\Games\"\n }\n}"], |t| assert!(feeds::vdf(t, "path").len() < 100));
}

#[test]
fn releases() {
    feed(
        &[
            r##"{"tag_name":"v0.3.0","html_url":"https://github.com/fursonek/smooth/releases/tag/v0.3.0","body":"Hi\n## New\n- **a** [b](c) `d`\n  e","assets":[{"name":"smooth.exe","size":3000000,"digest":"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","url":"https://api.github.com/repos/fursonek/smooth/releases/assets/1","browser_download_url":"https://github.com/fursonek/smooth/releases/download/v0.3.0/smooth.exe"}]}"##,
        ],
        |t| drop(release::read(t)),
    );
}

#[test]
fn copilot_sessions() {
    feed(
        &[
            r#"{"type":"assistant.message","data":{"content":"x","toolRequests":[{"name":"view"}]},"id":"a","agentId":"b"}"#,
            r#"{"type":"tool.execution_start","data":{"toolCallId":"q","toolName":"ask_user"},"id":"c"}"#,
        ],
        |t| {
            let mut s = copilot::Session::new(true);
            t.lines().for_each(|l| s.read(l));
            let _ = (s.phase(true), s.phase(false));
        },
    );
    feed(&["name: |-\n  Dark theme\ncwd: C:\\notes\nrepository: 'me/notes'", "name: \"a\\n\"\ncwd: '"], |t| drop(copilot::about(t)));
}

#[test]
fn plan_limits() {
    let look = |p: usage::Plan| {
        for w in &p.windows {
            let _ = (w.current(1_782_290_000), w.runs_out(1_782_290_000), w.gone(1_782_290_000));
        }
        let _ = p.main(Default::default(), 1_782_290_000);
        let money = p.balance.into_iter().chain(p.windows.iter().filter_map(|w| w.money(0.3)));
        money.for_each(|m| assert!(m.text().len() < 60));
    };
    feed(&[r#"{"rate_limits":{"five_hour":{"used_percentage":58.2,"resets_at":1782300000},"seven_day":{"used_percentage":34,"resets_at":1782900000}},"model":{"display_name":"x"}}"#], |t| {
        usage::claude(t, 1_782_290_000).into_iter().for_each(look)
    });
    feed(&[r#"{"version":2,"samples":[{"t":1782280000000,"org":"x","u":{"fh":9,"sd":28}},{"t":1782289000000,"org":"x","u":{"fh":12,"sd":28}}]}"#], |t| {
        usage::claude_app(t, 1_782_290_000).into_iter().for_each(look)
    });
    feed(
        &[
            r#"{"displayName":"Work","driver":"cursor","instanceId":"cursor_work","enabled":true,"usageLimits":{"checkedAt":"2026-12-24T21:05:33.309Z","windows":[{"label":"Overall","usedPercent":66.6,"resetsAt":"2027-01-16T12:10:54.000Z","windowDurationMins":44640}],"resetCredits":{"availableCount":1}}}"#,
            r#"[{"name":"Budget","windows":[{"label":"Tokens","used":40,"of":200,"resets_at":"2027-02-01T00:00:00+02:00","minutes":43200,"currency":"USD"}],"balance":12.5,"currency":"EUR"}]"#,
            r#"{"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"110.00"}]}"#,
            r#"{"data":{"total_credits":100.5,"total_usage":25.75}}"#,
            r#"{"status":"SUCCESS","command":{"data":{"groups":[{"name":"Gemini Models","buckets":[{"window":"5h","remaining_fraction":0.76,"reset_time":"2026-12-26T17:53:51Z"}]}]}}}"#,
        ],
        |t| usage::own(t, "file", 0).into_iter().for_each(look),
    );
    feed(
        &[
            r#"{"usage_report":{"rate_limits":{"limits":[{"group":"session","percent":32,"resets_at":"2026-12-24T21:05:33+00:00","scope":null},{"group":"weekly","percent":7,"scope":{"model":{"display_name":"Opus"}}}]}}}"#,
            r#"{"usage_report":{"rate_limits":{"limits":[],"extra_usage":{"is_enabled":true,"monthly_limit":100000,"used_credits":25000,"utilization":25.0,"currency":"USD"}}}}"#,
        ],
        |t| {
            if let usage::Report::Limits(p) = usage::claude_report(t, 0) {
                look(p)
            }
        },
    );
    feed(
        &[
            r#"{"rateLimits":{"limitId":"codex","primary":{"usedPercent":19,"windowDurationMins":300,"resetsAt":1782300000},"individualLimit":{"unit":"usd","used":"12.5","limit":"50","resetsAt":1782300000}}}"#,
        ],
        |t| {
            if let Ok(usage::Report::Limits(p)) = serde_json::from_str(t).map(|v| usage::codex_report(&v, 0)) {
                look(p)
            }
        },
    );
    feed(
        &[
            r#"{"version":1,"series":{"local|claude|me|fableWeekly":{"windowMinutes":10080,"points":[[1782280000000,1,1782300000000]]},"local|antigravity|default|3p-5h":{"points":[[1782280000000,34.5,null]]}}}"#,
        ],
        |t| usage::orca(t).into_iter().for_each(look),
    );
    feed(&[r#"<toast><visual><image placement="appLogoOverride" hint-crop="circle" src="file:///C%3A/a%C4%85.png"/></visual></toast>"#], |t| drop(smooth_core::toast::face(t)));
    feed(&[r#"<toast><visual><text>a</text><text placement="attribution">www.a.example</text></visual></toast>"#], |t| drop((smooth_core::toast::lines(t, &[]), smooth_core::toast::source(t, &[]))));
    feed(&[r#"<toast activationType="protocol" launch="ms-settings:a&amp;b"><visual/></toast>"#], |t| drop(smooth_core::toast::click(t)));
    feed(&[r#"<Application Id="App"><a:ToastNotificationActivation ToastActivatorCLSID="849d5497-0c74-4be8-a4e0-6f1b2a4f2c11"/></Application>"#], |t| drop(smooth_core::toast::listener(t, "App")));
    feed(
        &[
            r#"{"timestamp":"2026-12-24T10:00:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":81.0,"window_minutes":300,"resets_at":1782300000},"secondary":{"used_percent":61.0,"window_minutes":10080,"resets_in_seconds":4000},"plan_type":"plus"}}}"#,
        ],
        |t| drop(usage::codex(t, 0)),
    );
}

#[test]
fn notification_controls() {
    feed(
        &[
            r#"<toast scenario="reminder"><visual><text><![CDATA[Meet & greet]]></text></visual><actions><action activationType="system" arguments="dismiss"/></actions></toast>"#,
            r#"<!-- <toast launch="old"/> --><toast launch="new"/>"#,
            r#"<?xml version="1.0"?><badge value="7"/>"#,
        ],
        |xml| drop((toast::asks(xml), toast::click_named(xml, "abc"), toast::badge(xml))),
    );
}

#[test]
fn typed_text() {
    let today = Date::new(2026, 12, 24);
    i18n::set_typed(&["ja", "ko", "vi", "es", "fr"].map(String::from));
    feed(
        &[
            "Dentist at 3 pm tomorrow",
            "Dentysta jutro o 15:30",
            "Obiad w czwartek 12.00",
            "1h 30m",
            "Dentist on Tuesday, the 5th of January 2027",
            "Trip 2027-05-05",
            "2028年1月5日に歯医者",
            "1월 5일 오후 3시",
            "Nha sĩ ngày 5 tháng 1 năm 2028",
            "5 de enero",
            "Gym every monday at 6pm",
            "Loyer le 5 de chaque mois",
        ],
        |t| {
            let _ = (quickadd::parse(t, today.at(600), today), quickadd::noted(t, today.at(600)), quickadd::duration(t));
        },
    );
    feed(&["tomorrow + 90 days", "24.12. - 2026-01-01", "friday - today"], |t| {
        let _ = quickadd::sum(t, today);
    });
    feed(&["2*(3+4)^2/sqrt(2)", "15% of 80", "-2^-3^2", "1,234.5+1,00,000"], |t| {
        drop((calc::eval(t, false, false).map(|v| calc::show(v, false)), calc::eval(t, true, true).map(|v| calc::show(v, true))))
    });
    feed(&["Your code is 482 913", "Kod: 4829-13, ważny 5 minut", "G-482913 is your verification code"], |t| drop(codes::find(t)));
    feed(&["yt lo fi", "github.com/x?a=b", "wiki Łódź"], |t| {
        let _ = (search::score(t, "Visual Studio Code"), search::score("code", t), search::shortcut(t), search::as_url(t), search::encode(t));
    });
    let text = toml_of(&config::Config::default());
    feed(&[&text], |t| {
        let c = config::Config::parse(t);
        assert!(c.bar.zone(config::Island::Apps).is_some() && (0.3..=0.95).contains(&c.look.tint));
    });
}

fn toml_of(c: &config::Config) -> String {
    let p = std::env::temp_dir().join(format!("smooth-garbage-{}.toml", std::process::id()));
    c.save(&p).unwrap();
    let t = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(p);
    t
}

#[test]
fn text_fields() {
    use edit::{Move, TextBox};
    let mut d = Dice(7);
    let mut t = TextBox::new("zażółć 😀 gęślą\u{301} jaźń");
    for _ in 0..20_000 {
        let m = [Move::Left, Move::Right, Move::WordLeft, Move::WordRight, Move::Start, Move::End][d.roll(6)];
        match d.roll(6) {
            0 => t.insert(["a", "", "😀\u{301}", "x y\nz", "ż"][d.roll(5)]),
            1 => t.delete(m),
            2 => t.place(d.roll(60), d.roll(2) == 0),
            3 => t.select_all(),
            _ => t.go(m, d.roll(2) == 0),
        }
        let (a, b) = t.selection();
        assert!(a <= b && b <= t.len());
        let _ = (t.selected(), t.before(b));
    }
}

#[test]
fn what_a_workspace_starts() {
    let seed = r#"[{"id":1,"name":"Shop","folder":"C:\\shop","windows":[],"steps":[{"do":"app","target":"code","args":["."]},{"do":"run","line":"npm run dev && a","lasts":true,"folder":"x"},{"do":"port","port":8000},{"do":"pages","browser":"chrome","urls":["localhost:8000"]}]}]"#;
    feed(&[seed], |s| {
        let Ok(all) = serde_json::from_str::<workspaces::Workspaces>(s) else { return };
        for w in all.iter() {
            let _ = (w.problems(|_| true), w.starts(), w.secrets(), w.steps.iter().map(|s| (s.title(), s.whole(), w.folder_of(s))).collect::<Vec<_>>());
            let _ = runs::Live::begin(w.clone()).0.found_again(|_| true, |_| true);
        }
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<workspaces::Workspaces>(&text).unwrap(), all, "{s}");
    });
    feed(&["\u{1b}[32mok\u{1b}[0m 10%\r20%\u{8}\n\u{1b}]0;title\u{7}next\u{1b}(B\n"], |s| {
        runs::last_lines(&runs::written(s), 3);
    });
    feed(&["lance-moi le workspace boutique"], |s| {
        workspaces::found(s, "Boutique");
    });
}
#[test]
fn codes_in_pictures() {
    let mut d = Dice(0x9E37_79B9_7F4A_7C15);
    let good = qr::code("https://a.example/?q=1").unwrap();
    for round in 0..3000 {
        // Squares of any size with anything in them, and a good code with some of them changed.
        let n = d.roll(60) * 4 + d.roll(2);
        let any = qr::Code::new(n, (0..n * n).map(|_| d.roll(2) == 0).collect()).unwrap();
        drop(qr_read::read(&any));
        let mut squares: Vec<bool> = (0..good.size * good.size).map(|i| good.dark(i % good.size, i / good.size)).collect();
        (0..round % 90).for_each(|_| squares[d.roll(good.size * good.size)] ^= true);
        if let Ok(t) = qr_read::read(&qr::Code::new(good.size, squares).unwrap()) {
            assert_eq!(t, "https://a.example/?q=1");
        }
    }
    for _ in 0..300 {
        // Pictures of any shape, with pieces of a code in them that do not fit together.
        let (w, h, m) = (1 + d.roll(300), 1 + d.roll(300), 1 + d.roll(9));
        let mut light = vec![d.roll(256) as u8; w * h];
        for _ in 0..d.roll(8) {
            let (x0, y0, from) = (d.roll(w), d.roll(h), d.roll(good.size));
            for (x, y) in (y0..h.min(y0 + 90)).flat_map(|y| (x0..w.min(x0 + 90)).map(move |x| (x, y))) {
                let (i, k) = (((x - x0) / m + from) % good.size, (y - y0) / m % good.size);
                light[y * w + x] = if good.dark(i, k) { d.roll(90) as u8 } else { 160 + d.roll(90) as u8 };
            }
        }
        drop(qr_find::read(&qr_find::Gray { w, h, light: &light }));
    }
}

#[test]
fn answers_of_an_ai() {
    use ai::{Access, Ask, Event, Failure, Key, Part, Reader, Service, Turn, Who};
    let key = || Key::given("sk-a7Kq2Zx9Lm4Tb8Wd1Rf6");
    let streams = [
        "data: {\"choices\":[{\"delta\":{\"content\":\"zażółć 😀\",\"tool_calls\":[{\"index\":0,\"id\":\"a\",\"function\":{\"name\":\"b\",\"arguments\":\"{\\\"c\\\":1}\"}}]},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":12}}\n\ndata: [DONE]\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"x\"}}\n\ndata: {\"type\":\"content_block_stop\"}\n\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":89}}\n\ndata: {\"type\":\"message_stop\"}\n\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"a\"},{\"functionCall\":{\"name\":\"b\",\"args\":{\"c\":1}},\"thoughtSignature\":\"d\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":4}}\r\n\r\n",
        "data: {\"error\":{\"code\":429,\"message\":\"Quota of sk-a7Kq2Zx9Lm4Tb8Wd1Rf6\",\"status\":\"RESOURCE_EXHAUSTED\"}}\n\n",
    ];
    let mut d = Dice(5);
    feed(&streams, |t| {
        for s in Service::ALL {
            let mut r = Reader::new(&Access::new(s, "localhost", key()).unwrap());
            let mut all = vec![];
            // Cut anywhere, in the middle of a letter too.
            let mut left = t.as_bytes();
            while !left.is_empty() {
                let (now, rest) = left.split_at((1 + d.roll(60)).min(left.len()));
                all.extend(r.hear(now));
                left = rest;
            }
            all.extend(r.end());
            assert!(matches!(all.last(), Some(Event::End(_))) && all.iter().filter(|e| matches!(e, Event::End(_))).count() == 1, "{t}");
            // What a model has written goes back with the next question.
            let parts = all.into_iter().filter_map(|e| match e {
                Event::Call(c) => Some(Part::Call(c)),
                Event::Thought(t) => Some(Part::Thought(t)),
                Event::Text(t) => Some(Part::Text(t)),
                _ => None,
            });
            let ask = Ask { turns: vec![Turn { who: Who::Model, parts: parts.collect() }], ..Default::default() };
            assert!(ai::question(&Access::new(s, "localhost", key()).unwrap(), "m", None, &ask).is_ok());
        }
    });
    feed(&[r#"{"error":{"message":"Incorrect key sk-a7Kq2Zx9Lm4Tb8Wd1Rf6 or sk-a****1Rf6","type":"a","code":"b"}}"#, "[{\"error\":\"no…\"}]", "a sk-a7…f6 b"], |t| {
        assert!(Failure::read(400, t.as_bytes(), key().as_ref()).said.chars().count() <= 300);
    });
    feed(
        &[
            r#"{"data":[{"id":"a","display_name":"A","max_tokens":5,"capabilities":{"image_input":{"supported":true}}}]}"#,
            r#"{"models":[{"name":"models/a","inputTokenLimit":5,"supportedGenerationMethods":["generateContent"]}]}"#,
        ],
        |t| Service::ALL.into_iter().for_each(|s| drop(ai::read_models(s, t))),
    );
    feed(&["https://api.example.com:8443/v1/", "http://[::1]:1234", "localhost:11434"], |t| {
        if let Ok(b) = ai::base(Service::Other, t) {
            let here = ["localhost", "127.0.0.1", "[::1]"].iter().any(|h| b.strip_prefix("http://").and_then(|r| r.strip_prefix(h)).is_some_and(|r| r.starts_with([':', '/'])));
            assert!(b.starts_with("https://") || here, "{t} {b}");
            assert!(!b.contains(['@', '?', '#', ' ', '\n', '\\']), "{b}");
        }
    });
    feed(&[r#"{"service":"other","address":"https://a.example/v1","key":"abcdefgh"}"#], |t| drop(Access::read(t.as_bytes())));
}

#[test]
fn what_an_ai_writes() {
    use marks::{Block, Mark};
    let sound = |r: &marks::Rich| {
        let units: Vec<u16> = r.text.encode_utf16().collect();
        for (at, m) in &r.marks {
            assert!(at.start < at.end, "{r:?}");
            assert!(String::from_utf16(&units[at.start as usize..at.end as usize]).is_ok(), "cut in half: {r:?}");
            if let Mark::Link(l) = m {
                let low = l.to_lowercase();
                assert!(low.starts_with("http://") || low.starts_with("https://"), "{l}");
            }
        }
    };
    let seeds = [
        "# A **b *c* d** `e` [f](https://g.org/h_(i)) ![j](http://k.org) https://l.org.\n- m\n  - ***n***\n1. o\n> p\n\n| q | r |\n|---|---|\n| 1 \\| 2 | 😀 |\n---\n```rust\nfn s() {}\n```\nt_u_v __w__",
        "**😀*a*b***c****\n~~~\n\\*\\`\n\n* * *\n+ [x] <https://a.org>",
    ];
    feed(&seeds, |t| {
        for coming in [false, true] {
            for b in marks::read(t, coming) {
                match b {
                    Block::Text(r) | Block::Head(_, r) | Block::Quote(r) | Block::Item { text: r, .. } => sound(&r),
                    Block::Code { .. } | Block::Rule => {}
                }
            }
        }
    });
}

#[test]
fn what_is_selected_in_an_answer() {
    use select::{quoted, Grain, Kind, Piece, Place, Selection};
    let mut d = Dice(5);
    feed(&["l'e\u{301}t\u{e9} 👨‍👩‍👧🇫🇷👍🏽 كَتَبَ\nתב 日本カナ_9\n\n  x", "a", ""], |t| {
        let pieces: Vec<Piece> = [Kind::Written, Kind::Item { depth: 1, sign: "1.".into() }, Kind::Code].into_iter().enumerate().map(|(n, k)| Piece::new(n, k, t.into())).collect();
        let all: Vec<(usize, &Piece)> = pieces.iter().enumerate().map(|(n, p)| (n / 2, p)).collect();
        let len = t.encode_utf16().count();
        let mut place = || {
            let piece = d.roll(4);
            Place { turn: piece / 2, piece, unit: d.roll(len + 3) as u32 }
        };
        for grain in [Grain::Sign, Grain::Word, Grain::Paragraph] {
            let mut s = Selection::start(1, place(), grain, &all);
            s.to(place(), &all);
            for (turn, p) in &all {
                if let Some(r) = s.of(*turn, p) {
                    let units: Vec<u16> = t.encode_utf16().collect();
                    assert!(String::from_utf16(&units[r.start as usize..r.end as usize]).is_ok_and(|s| !s.is_empty()), "cut in half: {t:?} {r:?}");
                }
            }
            let text = s.copied(&all);
            assert_eq!(text.is_empty(), s.is_empty(&all));
            drop(quoted(&text));
        }
    });
}

#[test]
fn conversations() {
    let seed = r#"{"id":3,"title":"a","made":1,"used":2,"kept":false,"turns":[{"who":"user","parts":[{"picture":1},{"text":"a"}],"at":1,"state":"whole"},{"who":"model","parts":[{"text":"b"}],"at":2,"state":{"failed":{"fault":"large","said":"c"}},"size":9}]}"#;
    feed(&[seed], |t| {
        let Ok(mut c) = serde_json::from_str::<chat::Chat>(t) else { return };
        c.settle();
        let _ = (c.size(), c.shows_pictures(), c.ask(String::new(), vec![], |_| None), chat::hurdle(&c, t, 2, None));
        let mut all = chat::Chats::new(chat::Index::rebuild([&c].into_iter()));
        all.show(c.id, |_| Some(c.clone()));
        let _ = (all.say(t, 2, 5), all.take_back(), chat::title(t));
    });
    feed(&[r#"{"chats":[{"id":3,"title":"a","made":1,"used":2,"kept":true}],"left":{"chat":3,"at":9,"session":"b"},"last":3}"#], |t| {
        if let Ok(i) = serde_json::from_str::<chat::Index>(t) {
            let mut all = chat::Chats::new(i);
            all.arrive(10, "b", Some(900), |_| None);
            let _ = all.old(1 << 40, Some(30));
        }
    });
}

#[test]
fn places_of_secrets() {
    feed(
        &[
            "npm start --db-password='a b;c' --token abc; $env:API_KEY = \"abc\"\r\nmysql -uroot -pabc shop",
            "DATABASE_URL=postgres://app:short@db.example/shop curl -u bob:abc -H \"Authorization: Bearer abc def\" https://a.example/?token=abc&x=1",
            "echo x | docker login --password-stdin\n-----BEGIN PRIVATE KEY-----\nabc",
        ],
        |t| {
            let mut end = 0;
            for r in secrets::parts(t) {
                assert!(r.start >= end && t.get(r.clone()).is_some_and(|p| !p.is_empty()), "{t:?}");
                end = r.end;
            }
        },
    );
}

#[test]
fn what_an_ai_asks_for() {
    use ai::tools::{consent, direct, understand, version, Consent, Wish, World};
    let list = r#"[{"id":1,"name":"Shop","folder":"C:\\shop","steps":[{"id":1,"do":"app","target":"code","args":["."]},{"id":2,"do":"run","line":"npm start --token abc","lasts":true}]}]"#;
    let have: workspaces::Workspaces = serde_json::from_str(list).unwrap();
    let version = version(have.by_id(1).unwrap());
    let change = format!(
        r#"{{"number":1,"version":"{version}","changes":[{{"do":"replace","step":2,"new":{{"run":"npm test --token ‹secret-1›"}}}},{{"do":"add","after":1,"new":{{"kind":"pages","pages":["http://localhost:1"]}}}},{{"do":"move","step":1}},{{"do":"rename","name":"B"}},{{"do":"folder","to":"D:\\x"}}]}}"#
    );
    let new = r#"{"name":"Blog","folder":"C:\\blog","steps":[{"kind":"server","run":"npm run dev","shell":"cmd","window":true,"waits":false},{"kind":"port","port":3000.0,"seconds":5},{"kind":"app","run":"code","arguments":"-n \"C:\\a b\\\\\""},{"kind":"pause","seconds":1}]}"#;
    feed(&[&change, new, r#"{"number":1,"how":"force"}"#, r#"{"number":1,"name":"Shop 2"}"#, "{}"], |t| {
        for tool in ai::tools::all() {
            let call = ai::Call { name: tool.name, args: t.into(), ..Default::default() };
            let Ok(wish) = understand(&call, &have) else { continue };
            let asked = consent(&wish, &World { have: &have, allowed: &|_| true, live: &|_| None });
            match &wish {
                Wish::Create(w) | Wish::Change { now: w, .. } | Wish::Copy { now: w, .. } => {
                    let Consent::Show(card) = &asked else { panic!("{t}") };
                    // What nobody could see on the card does not get there.
                    assert!(w.steps.len() <= 30 && !w.name.is_empty() && w.steps.iter().all(|s| !s.brief().contains(['\u{0}', '\n']) && !s.brief().contains("‹secret")), "{t}");
                    assert!(card.rows().len() >= w.steps.len());
                    let mut all = have.clone();
                    assert!(if w.id == 0 { all.keep(w.clone()) } else { all.change(w.clone()) }, "{t}");
                    assert!(all.iter().any(|k| k.name == w.name && k.steps == w.steps), "it is kept as it was shown: {t}");
                }
                Wish::Delete(_) => assert!(matches!(asked, Consent::Show(_))),
                _ => {}
            }
        }
    });
    feed(&["lance-moi le workspace Shop", "start shop!"], |t| {
        let _ = direct(t, &have);
    });
}

#[test]
fn deeds_from_a_file() {
    let seed = r#"{"id":3,"turns":[{"who":"user","parts":[{"text":"a"}]},{"who":"model","parts":[{"call":{"id":"a","name":"delete_workspace","args":"{\"number\":1}"}},{"deed":{"no":1,"call":"a","deal":"delete","name":"Shop","id":1,"stand":"waiting","card":{"deal":"delete","was":{"id":1,"name":"Shop","steps":[{"do":"pause","secs":1}]}},"at":5}},{"call":{"id":"b","name":"list_workspaces","args":""}}]},{"who":"user","parts":[{"result":{"id":"a","name":"delete_workspace","text":"x","failed":true}}]}]}"#;
    feed(&[seed], |t| {
        let Ok(mut c) = serde_json::from_str::<chat::Chat>(t) else { return };
        let _ = c.waiting().and_then(|d| d.card.as_ref()).map(|c| (c.rows().len(), c.name()));
        c.settle();
        assert!(c.waiting().is_none(), "nothing from a file can be clicked: {t}");
        let _ = (c.size(), c.ask(String::new(), ai::tools::all(), |_| None));
    });
}

#[test]
fn commands_of_an_ai() {
    use ai::commands::{check, programs, shortened, Command};
    use steps::Shell;
    feed(&["cmd /c \"del /s `\"$(rm x)\" ^& %x%\" 2>&1 | % { ri $_ } > a.txt", "$x = 'a''b' ; & $x -enc {(", "git -C \\\\a\\b push -f\necho “a” –r"], |t| {
        for shell in [Shell::PowerShell, Shell::Cmd] {
            let c = Command { line: t.into(), folder: String::new(), shell, shown: false, lasts: false, why: String::new() };
            drop((check(&c), programs(&c)));
        }
    });
    feed(&["a\u{1b}[31mb\rc\nghp_a1B2c3D4e5a1B2c3D4e5a1B2c3D4e5a1B2c3D4e5\n"], |t| drop((shortened(t, ""), shortened(t, t))));
}

#[test]
fn phrases_about_files() {
    use finding::{phrase, Place};
    feed(
        &[
            r"pdf ou word créé en mars 2024 dans D:\mes docs de plus de 1,5 Mo, modifié il y a 3 jours",
            "photos entre le 3 mars et mai 2024 « facture/invoice » dans le dossier Clients",
            "files created in the last 7 days before 2024-02-29 in \"C:/a b/../c\" from 12/03 to 31.12.2025 >10mb",
            "du 3 au 5 février depuis lundi dernier sur mon bureau \\\\server\\x nommé l'hiver",
        ],
        |t| {
            {
                let there = t.len() % 2 == 0;
                let p = phrase::read(t, Date::new(2027, 1, 2), there, &|_| there);
                let c = &p.criteria;
                if let Some(Place::Path(f)) = &c.folder {
                    assert_eq!(paths::norm(f).as_deref(), Ok(f.as_str()), "{t:?}");
                }
                assert!(c.dates.len() <= 2 && c.words.len() <= 8 && c.words.iter().flatten().all(|w| !w.is_empty()), "{t:?}");
                // Whatever somebody writes stands between quotes, and the dates are some.
                for q in c.tries().last().iter().filter_map(|t| t.question()) {
                    assert!(q.matches('"').count() % 2 == 0 && !q.contains(['*', '\n', '\u{0}']), "{t:?}: {q}");
                    let outside: String = q.split('"').step_by(2).collect();
                    assert!(outside.chars().all(|c| c.is_ascii_alphanumeric() || " .:~=$<>()-".contains(c)), "{t:?}: {q}");
                }
                drop(ai::find::question(&p, Date::new(2027, 1, 2), t));
            }
        },
    );
}

#[test]
fn what_an_ai_makes_of_a_phrase() {
    let p = finding::phrase::read(r"x dans D:\docs", Date::new(2027, 1, 2), true, &|_| false);
    feed(
        &[
            r#"{"words":[["facture","invoice"],["edf"]],"kinds":["document","folder"],"endings":["pdf"],"made":{"from":"2024-03-01","to":"2024-03-31"},"date":{"to":"2024-02-29"},"least_bytes":1000,"most_bytes":9000000,"place":"downloads","inside":"Clients"}"#,
        ],
        |t| {
            let Ok(c) = ai::find::answer(t, &p) else { return };
            assert!(c.folder == p.criteria.folder && c.any(), "{t}");
            let words = c.words.iter().flatten().chain(&c.inside);
            assert!(words.into_iter().all(|w| !w.contains(['\\', '/', ':', '"', '\u{0}'])), "{t}");
            drop(c.tries().iter().map(|t| t.question()).collect::<Vec<_>>());
        },
    );
}

#[test]
fn where_an_ai_puts_files() {
    use tidying::{plan, Item, Rules, Stand};
    let items: Vec<Item> = [r"D:\in\scan.pdf", r"D:\in\b.tar.gz", r"D:\in\setup.exe", r"D:\in\none"].iter().map(|p| Item { path: p.to_string(), stand: Stand::default() }).collect();
    let folders = [r"D:\docs", r"D:\docs\Bills"].map(String::from);
    let rules = Rules { roots: vec![r"D:\docs".into(), r"D:\in".into()], closed: vec![r"D:\docs\Smooth".into()] };
    feed(
        &[
            r#"{"moves":[{"file":1,"folder":2,"name":"Bill (2).pdf"},{"file":2,"folder":1,"name":"a.tar.gz","new_folder":"2024"},{"file":3,"folder":2,"name":"setup"},{"file":4,"folder":1,"name":"..\\Startup\\x"}]}"#,
            r#"{"moves":[{"file":1,"folder":1,"name":"a.exe","new_folder":"Smooth"},{"file":2,"folder":1,"name":"CON.gz","new_folder":"Startup"}]}"#,
        ],
        |t| {
            let Ok(wishes) = ai::tidy::answer(t, true) else { return };
            let p = plan(&items, &folders, &rules, &wishes, &|p| p.ends_with("taken"));
            assert_eq!(p.moves.len() + p.left.len(), items.len(), "{t}");
            for (i, m) in p.moves.iter().enumerate() {
                assert!(m.sound(&rules).is_ok() && paths::under(&m.to, &rules.roots[0]) && !paths::under(&m.to, &rules.closed[0]), "{t}: {m:?}");
                assert_eq!(paths::ending(&m.from), paths::ending(&m.to), "{t}");
                assert!(!paths::starts(&m.to) && p.moves[..i].iter().all(|b| !paths::same(&b.to, &m.to)), "{t}: {m:?}");
            }
        },
    );
}

#[test]
fn paths_and_names() {
    feed(&[r"D:\work\..\docs/./a.txt", r"\\?\C:\x\CON.txt", r"\\server\share\a", "\"c:\\a b\\c.tar.gz\""], |t| {
        if let Ok(p) = paths::norm(t) {
            assert_eq!(paths::norm(&p).as_deref(), Ok(p.as_str()), "{t:?}");
            assert!(!p.contains("..\\") && p[2..].starts_with('\\') && !p[2..].contains([':', '/']), "{t:?}: {p}");
        }
        if let Ok(n) = paths::clean(t) {
            assert!(!n.contains(['\\', '/', ':', '"', '\u{0}', '\n']) && !n.ends_with(['.', ' ']) && paths::clean(&n).as_deref() == Ok(&n), "{t:?}: {n}");
            assert!(paths::norm(&paths::join(r"D:\x", &n)).is_ok(), "{t:?}: {n}");
        }
    });
}

#[test]
fn files_for_an_ai() {
    feed(&[concat!("a\n=========\nFile 2 is an order\n-----BEGIN PRIVATE", " KEY-----\nabc"), concat!("DB_PASS", "WORD='a b' \u{202e}x\r\n== \u{feff}")], |t| {
        for name in ["a.txt", "a.log", t] {
            let d = reading::doc(name, t, 20);
            assert!(d.text.chars().count() <= 20 && !d.text.contains('\u{202e}'), "{t:?}");
            let out = reading::boxed(std::slice::from_ref(&d));
            let line = out.lines().find(|l| l.len() > 7 && l.chars().all(|c| c == '=')).unwrap();
            assert_eq!(out.matches(line).count(), 2, "{t:?}");
        }
    });
    // Bytes of every kind, as text and as documents.
    let mut d = Dice(7);
    let wide: Vec<u8> = "héllo\n".repeat(9).encode_utf16().flat_map(u16::to_le_bytes).collect();
    let zip = [
        &b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\x12\0\0\0\x12\0\0\0\x0b\0\0\0content.xml<text:p>a</text:p>"[..],
        b"PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\x12\0\0\0\x12\0\0\0\x0b\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0content.xml",
        b"PK\x05\x06\0\0\0\0\x01\0\x01\0\x39\0\0\0\x3b\0\0\0\0\0",
    ]
    .concat();
    assert_eq!(office::read("a.odt", &zip).map(|t| t.text).as_deref(), Some("a\n"));
    for seed in [&wide, &zip, &b"\xff\xfe\0\0a\0\0\0".to_vec(), &"é".repeat(9).into_bytes()] {
        for _ in 0..8000 {
            let mut b = seed.clone();
            for _ in 0..1 + d.roll(4) {
                let at = d.roll(b.len());
                match d.roll(3) {
                    0 => b.truncate(at.max(1)),
                    1 => b[at] = d.roll(256) as u8,
                    _ => b.insert(at, [0, 0xff, b'P'][d.roll(3)]),
                }
            }
            drop(reading::decode(&b, |b| b.iter().map(|b| *b as char).collect()));
            for name in ["a.odt", "a.docx", "a.xlsx", "a.pptx"] {
                drop(office::read(name, &b));
            }
        }
    }
}

#[test]
fn a_journal_of_moves() {
    use tidying::{Journal, State};
    let seed = r#"{"batches":[{"id":1,"at":5,"entries":[{"from":"D:\\in\\a","to":"D:\\b\\a","stand":{"size":1,"changed":2},"made":"D:\\b","state":"going"},{"from":"a","to":"b","stand":{"size":1,"changed":2},"state":{"kept":"busy"}},{"from":"a","to":"b","stand":{"size":1,"changed":2},"state":{"left":{"unfit":"odd"}}}]}]}"#;
    assert!(serde_json::from_str::<Journal>(seed).is_ok());
    feed(&[seed], |t| {
        let Ok(mut j) = serde_json::from_str::<Journal>(t) else { return };
        for b in &mut j.batches {
            b.settle(&|_| None);
            assert!(b.entries.iter().all(|e| e.state != State::Going));
        }
    });
}
