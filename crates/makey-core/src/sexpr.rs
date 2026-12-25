use crate::error::{MakeyError, MakeyResult};

/// Maximum S-expression document byte size (32 MiB) to bound memory allocation.
pub const MAX_SEXPR_BYTES: usize = 32 * 1024 * 1024;
/// Maximum nested parenthesis depth to prevent stack overflow on hostile inputs.
pub const MAX_SEXPR_DEPTH: usize = 256;

/// Recursive S-expression node representing KiCad `.kicad_sch` / `.kicad_pcb` trees.
#[derive(Debug, Clone, PartialEq)]
pub enum SExpr {
    Atom(String),
    Str(String),
    List(Vec<SExpr>),
}

impl SExpr {
    pub fn as_scalar(&self) -> Option<&str> {
        match self {
            Self::Atom(s) | Self::Str(s) => Some(s.as_str()),
            Self::List(_) => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        self.as_scalar()?.parse::<f64>().ok()
    }

    pub fn tag(&self) -> Option<&str> {
        match self {
            Self::List(items) => items.first().and_then(|item| item.as_scalar()),
            _ => None,
        }
    }

    pub fn children(&self) -> &[SExpr] {
        match self {
            Self::List(items) => items.as_slice(),
            _ => &[],
        }
    }

    pub fn find_child(&self, tag: &str) -> Option<&SExpr> {
        self.children().iter().find(|c| c.tag() == Some(tag))
    }

    pub fn find_children<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a SExpr> {
        self.children().iter().filter(move |c| c.tag() == Some(tag))
    }

    /// Returns the scalar argument immediately following the list tag.
    pub fn first_arg_str(&self) -> Option<&str> {
        self.children().get(1).and_then(|c| c.as_scalar())
    }

    /// Extracts `(tag x y ...)` coordinates when tag has at least two numeric values.
    pub fn pair_xy(&self) -> Option<(f64, f64)> {
        let items = self.children();
        if items.len() < 3 {
            return None;
        }
        Some((items[1].as_f64()?, items[2].as_f64()?))
    }

    /// Extracts `(tag x y [angle_deg])`, defaulting `angle_deg` to `0.0`.
    pub fn triple_xya(&self) -> Option<(f64, f64, f64)> {
        let items = self.children();
        if items.len() < 3 {
            return None;
        }
        let x = items[1].as_f64()?;
        let y = items[2].as_f64()?;
        let angle = items.get(3).and_then(|v| v.as_f64()).unwrap_or(0.0);
        Some((x, y, angle))
    }
}

/// Parses a KiCad S-expression document into a list of top-level nodes.
pub fn parse_sexpr_document(input: &str) -> MakeyResult<Vec<SExpr>> {
    if input.len() > MAX_SEXPR_BYTES {
        return Err(MakeyError::ParseError(format!(
            "S-expression document exceeds {} byte limit",
            MAX_SEXPR_BYTES
        )));
    }
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    let mut nodes = Vec::new();
    parser.skip_ws_and_comments();
    while parser.pos < parser.bytes.len() {
        nodes.push(parser.parse_node(0)?);
        parser.skip_ws_and_comments();
    }
    if nodes.is_empty() {
        return Err(MakeyError::ParseError(
            "empty S-expression document".to_string(),
        ));
    }
    Ok(nodes)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws_and_comments(&mut self) {
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else if b == b';' {
                while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn parse_node(&mut self, depth: usize) -> MakeyResult<SExpr> {
        self.skip_ws_and_comments();
        if self.pos >= self.bytes.len() {
            return Err(MakeyError::ParseError(
                "unexpected end of S-expression".to_string(),
            ));
        }
        match self.bytes[self.pos] {
            b'(' => self.parse_list(depth),
            b'"' => self.parse_string(),
            b')' => Err(MakeyError::ParseError(format!(
                "unexpected ')' at byte {}",
                self.pos
            ))),
            _ => self.parse_atom(),
        }
    }

    fn parse_list(&mut self, depth: usize) -> MakeyResult<SExpr> {
        if depth >= MAX_SEXPR_DEPTH {
            return Err(MakeyError::ParseError(format!(
                "S-expression nesting exceeds {MAX_SEXPR_DEPTH} levels"
            )));
        }
        self.pos += 1; // consume '('
        let mut items = Vec::new();
        loop {
            self.skip_ws_and_comments();
            if self.pos >= self.bytes.len() {
                return Err(MakeyError::ParseError("unclosed '('".to_string()));
            }
            if self.bytes[self.pos] == b')' {
                self.pos += 1;
                return Ok(SExpr::List(items));
            }
            items.push(self.parse_node(depth + 1)?);
        }
    }

    fn parse_string(&mut self) -> MakeyResult<SExpr> {
        self.pos += 1; // consume '"'
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(SExpr::Str(out));
            } else if b == b'\\' {
                if self.pos >= self.bytes.len() {
                    return Err(MakeyError::ParseError("dangling escape in string".into()));
                }
                let esc = self.bytes[self.pos];
                self.pos += 1;
                match esc {
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    other => out.push(other as char),
                }
            } else {
                out.push(b as char);
            }
        }
        Err(MakeyError::ParseError("unterminated string".to_string()))
    }

    fn parse_atom(&mut self) -> MakeyResult<SExpr> {
        let start = self.pos;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_whitespace() || b == b'(' || b == b')' || b == b'"' || b == b';' {
                break;
            }
            self.pos += 1;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|e| MakeyError::ParseError(format!("invalid UTF-8 atom: {e}")))?;
        Ok(SExpr::Atom(s.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_kicad_pcb_tree() {
        let src = r#"(kicad_pcb (version 20240108)
            (net 1 "VCC_5V")
            (footprint "LED_SMD:LED_0805_2012Metric"
                (property "Reference" "D1")
                (pad "1" smd rect (at 10.0 12.5) (net 1 "VCC_5V"))
            )
        )"#;
        let docs = parse_sexpr_document(src).unwrap();
        assert_eq!(docs[0].tag(), Some("kicad_pcb"));
        let fp = docs[0].find_child("footprint").unwrap();
        assert_eq!(fp.first_arg_str(), Some("LED_SMD:LED_0805_2012Metric"));
        let pad = fp.find_child("pad").unwrap();
        assert_eq!(pad.find_child("at").unwrap().pair_xy(), Some((10.0, 12.5)));
    }
}
