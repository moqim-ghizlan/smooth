//! How the views of the chat give way to each other: which way they go, and which lines of the list have left it.

/// What the chat shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scene {
    /// The conversations.
    List,
    Talk {
        id: u64,
        /// Nothing has been said in it.
        fresh: bool,
        /// Somebody has chosen it in the list, and not gone back to it.
        chosen: bool,
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    /// The list comes, from the side where lines begin.
    Open,
    /// The conversation comes back from the other side.
    Back,
    /// The line of that conversation becomes the conversation.
    Choose(u64),
    /// Another one begins.
    New,
}
pub fn between(was: Scene, is: Scene) -> Option<Move> {
    match (was, is) {
        (Scene::List, Scene::List) => None,
        (_, Scene::List) => Some(Move::Open),
        (Scene::Talk { id, .. }, Scene::Talk { id: now, .. }) if id == now => None,
        (_, Scene::Talk { fresh: true, chosen: false, .. }) => Some(Move::New),
        (Scene::List, Scene::Talk { id, chosen: true, .. }) => Some(Move::Choose(id)),
        (_, Scene::Talk { .. }) => Some(Move::Back),
    }
}

/// A line of the list: whose it is, how far down it begins, and how high it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub key: u64,
    pub y: f32,
    pub h: f32,
}
/// Lines next to each other have left the list and nothing else has changed: where they began, and how high they were.
pub fn folded(was: &[Line], is: &[Line]) -> Option<(f32, f32)> {
    let gone = was.len().checked_sub(is.len()).filter(|n| *n > 0 && !is.is_empty())?;
    let same = was.iter().zip(is).take_while(|(a, b)| a.key == b.key).count();
    let rest = was[same + gone..].iter().zip(&is[same..]).all(|(a, b)| a.key == b.key);
    rest.then(|| (was[same].y, was[same..same + gone].iter().map(|l| l.h).sum()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_view_comes_from_somewhere() {
        let talk = |id, fresh, chosen| Scene::Talk { id, fresh, chosen };
        for (was, is, way) in [
            (talk(1, false, false), Scene::List, Some(Move::Open)),
            (Scene::List, talk(1, false, false), Some(Move::Back)),
            (Scene::List, talk(1, true, false), Some(Move::New)),
            (Scene::List, talk(1, false, true), Some(Move::Choose(1))),
            (Scene::List, talk(2, true, true), Some(Move::Choose(2))),
            (talk(1, false, true), talk(2, true, false), Some(Move::New)),
            (talk(2, true, false), talk(1, false, false), Some(Move::Back)),
            (talk(2, true, false), talk(2, false, false), None),
            (Scene::List, Scene::List, None),
        ] {
            assert_eq!(between(was, is), way, "{was:?} {is:?}");
        }
    }
    /// Names of groups are higher than 100.
    fn list(keys: &[u64]) -> Vec<Line> {
        let mut y = 0.0;
        keys.iter()
            .map(|k| {
                let h = if *k > 100 { 30.0 } else { 46.0 };
                y += h;
                Line { key: *k, y: y - h, h }
            })
            .collect()
    }
    #[test]
    fn a_line_that_has_gone_leaves_its_place() {
        let was = list(&[101, 1, 2, 102, 3, 103, 4]);
        for (is, at) in [
            (&[101, 2, 102, 3, 103, 4][..], (30.0, 46.0)),
            (&[101, 1, 102, 3, 103, 4], (76.0, 46.0)),
            // The last one of a group takes the name along.
            (&[101, 1, 2, 103, 4], (122.0, 76.0)),
            (&[101, 1, 2, 102, 3], (198.0, 76.0)),
        ] {
            assert_eq!(folded(&was, &list(is)), Some(at));
        }
    }
    #[test]
    fn nothing_folds_when_more_than_that_has_changed() {
        let was = list(&[101, 1, 2, 3]);
        for is in [&[101, 1, 2, 3][..], &[101, 4, 1, 2, 3], &[101, 3, 2], &[101, 2, 1], &[]] {
            assert_eq!(folded(&was, &list(is)), None, "{is:?}");
        }
        assert_eq!(folded(&[], &[]), None);
    }
}
