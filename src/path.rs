//! A small reader for SVG path data, enough for the icons in the prototype.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Move(f32, f32),
    Line(f32, f32),
    /// Circular arc: radius, large arc, clockwise, end x, end y.
    Arc(f32, bool, bool, f32, f32),
    Close,
}

/// Reads M, L, H, V, A and Z in both cases. Icons are fixed text in this crate,
/// so anything else is a bug and panics in the tests.
pub fn parse(d: &str) -> Vec<Cmd> {
    let b = d.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    let mut op = b'M';
    loop {
        while i < b.len() && (b[i] == b' ' || b[i] == b',') {
            i += 1;
        }
        if i >= b.len() {
            return out;
        }
        if b[i].is_ascii_alphabetic() {
            op = b[i];
            i += 1;
            if op.eq_ignore_ascii_case(&b'z') {
                out.push(Cmd::Close);
                (x, y) = (sx, sy);
                continue;
            }
        }
        let (ox, oy) = if op.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
        let mut n = || number(b, &mut i);
        match op.to_ascii_uppercase() {
            b'M' => {
                (x, y) = (ox + n(), oy + n());
                (sx, sy) = (x, y);
                out.push(Cmd::Move(x, y));
                // Further pairs after a move are lines.
                op = if op == b'm' { b'l' } else { b'L' };
            }
            b'L' => {
                (x, y) = (ox + n(), oy + n());
                out.push(Cmd::Line(x, y));
            }
            b'H' => {
                x = ox + n();
                out.push(Cmd::Line(x, y));
            }
            b'V' => {
                y = oy + n();
                out.push(Cmd::Line(x, y));
            }
            b'A' => {
                let r = n();
                n();
                n();
                let (large, sweep) = (n() != 0.0, n() != 0.0);
                (x, y) = (ox + n(), oy + n());
                out.push(Cmd::Arc(r, large, sweep, x, y));
            }
            other => panic!("path command {} is not supported", other as char),
        }
    }
}

fn number(b: &[u8], i: &mut usize) -> f32 {
    while *i < b.len() && (b[*i] == b' ' || b[*i] == b',') {
        *i += 1;
    }
    let start = *i;
    let mut dot = false;
    while *i < b.len() {
        match b[*i] {
            b'-' if *i == start => {}
            b'.' if !dot => dot = true,
            b'0'..=b'9' => {}
            _ => break,
        }
        *i += 1;
    }
    std::str::from_utf8(&b[start..*i]).unwrap().parse().expect("number in path")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_relative_and_repeated_commands() {
        assert_eq!(
            parse("M18 6v12l-9-6zM6 6h2"),
            [
                Cmd::Move(18.0, 6.0),
                Cmd::Line(18.0, 18.0),
                Cmd::Line(9.0, 12.0),
                Cmd::Close,
                Cmd::Move(6.0, 6.0),
                Cmd::Line(8.0, 6.0),
            ]
        );
        assert_eq!(parse("M0 0 1.5.5")[1], Cmd::Line(1.5, 0.5));
    }

    #[test]
    fn reads_arcs() {
        assert_eq!(parse("M4 13a8 8 0 0 1 16 0")[1], Cmd::Arc(8.0, false, true, 20.0, 13.0));
    }

    #[test]
    fn every_icon_parses() {
        for d in crate::draw::ICONS {
            assert!(parse(d).len() > 1, "{d}");
        }
    }
}
