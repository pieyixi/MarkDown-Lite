#[derive(Clone, Debug, PartialEq)]
pub enum MathNode {
    Row(Vec<MathNode>),
    Text(String),
    Fraction(Box<MathNode>, Box<MathNode>),
    Scripts {
        base: Box<MathNode>,
        sub: Option<Box<MathNode>>,
        sup: Option<Box<MathNode>>,
    },
    Hat(Box<MathNode>),
}

pub fn parse(source: &str) -> MathNode {
    let mut parser = Parser::new(source);
    let parsed = parser.sequence(false);
    if parser.too_deep {
        MathNode::Text(source.to_owned())
    } else {
        parsed
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    depth: u8,
    too_deep: bool,
}

impl Parser {
    fn new(source: &str) -> Self {
        Self {
            chars: source.chars().collect(),
            pos: 0,
            depth: 0,
            too_deep: false,
        }
    }

    fn sequence(&mut self, stop_at_brace: bool) -> MathNode {
        let mut nodes = Vec::new();
        while self.pos < self.chars.len() {
            if stop_at_brace && self.chars[self.pos] == '}' {
                self.pos += 1;
                break;
            }
            let mut atom = self.atom();
            let mut sub = None;
            let mut sup = None;
            loop {
                match self.chars.get(self.pos).copied() {
                    Some('_') => {
                        self.pos += 1;
                        sub = Some(Box::new(self.atom()));
                    }
                    Some('^') => {
                        self.pos += 1;
                        sup = Some(Box::new(self.atom()));
                    }
                    _ => break,
                }
            }
            if sub.is_some() || sup.is_some() {
                atom = MathNode::Scripts {
                    base: Box::new(atom),
                    sub,
                    sup,
                };
            }
            push_node(&mut nodes, atom);
        }
        MathNode::Row(nodes)
    }

    fn required_group(&mut self) -> MathNode {
        self.skip_spaces();
        self.atom()
    }

    // Braces, scripts and bare commands can all recurse. Stop at the
    // common entry point and preserve the complete formula as plain text.
    fn atom(&mut self) -> MathNode {
        if self.depth >= 48 {
            self.too_deep = true;
            self.pos = self.chars.len();
            return MathNode::Text(String::new());
        }
        self.depth += 1;
        let result = self.read_atom();
        self.depth -= 1;
        result
    }

    fn read_atom(&mut self) -> MathNode {
        let Some(ch) = self.chars.get(self.pos).copied() else {
            return MathNode::Text(String::new());
        };
        match ch {
            '{' => {
                self.pos += 1;
                self.sequence(true)
            }
            '\\' => self.command(),
            '}' => {
                self.pos += 1;
                MathNode::Text("}".into())
            }
            c if c.is_whitespace() => {
                self.skip_spaces();
                MathNode::Text(" ".into())
            }
            _ => {
                self.pos += 1;
                MathNode::Text(ch.to_string())
            }
        }
    }

    fn command(&mut self) -> MathNode {
        self.pos += 1;
        if self.pos >= self.chars.len() {
            return MathNode::Text("\\".into());
        }
        if !self.chars[self.pos].is_alphabetic() {
            let ch = self.chars[self.pos];
            self.pos += 1;
            return MathNode::Text(match ch {
                ',' | ';' | ':' => " ".into(),
                '!' => String::new(),
                '|' => "‖".into(),
                '{' | '}' | '_' | '%' | '#' | '&' => ch.to_string(),
                _ => ch.to_string(),
            });
        }
        let start = self.pos;
        while self.pos < self.chars.len() && self.chars[self.pos].is_alphabetic() {
            self.pos += 1;
        }
        let name: String = self.chars[start..self.pos].iter().collect();
        match name.as_str() {
            "frac" => {
                let numerator = self.required_group();
                let denominator = self.required_group();
                MathNode::Fraction(Box::new(numerator), Box::new(denominator))
            }
            "hat" | "widehat" => MathNode::Hat(Box::new(self.required_group())),
            "text" | "mathrm" | "mathbf" | "operatorname" => self.required_group(),
            "left" | "right" => self.atom(),
            "quad" | "qquad" => MathNode::Text("  ".into()),
            "max" | "min" | "log" | "exp" | "sin" | "cos" | "tan" => MathNode::Text(name),
            _ => MathNode::Text(command_symbol(&name).unwrap_or(&name).to_owned()),
        }
    }

    fn skip_spaces(&mut self) {
        while self
            .chars
            .get(self.pos)
            .is_some_and(|character| character.is_whitespace())
        {
            self.pos += 1;
        }
    }
}

fn push_node(nodes: &mut Vec<MathNode>, node: MathNode) {
    match node {
        MathNode::Text(value) => {
            if let Some(MathNode::Text(previous)) = nodes.last_mut() {
                previous.push_str(&value);
            } else {
                nodes.push(MathNode::Text(value));
            }
        }
        other => nodes.push(other),
    }
}

fn command_symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "theta" => "θ",
        "lambda" => "λ",
        "mu" => "μ",
        "pi" => "π",
        "rho" => "ρ",
        "sigma" => "σ",
        "omega" => "ω",
        "Delta" => "Δ",
        "Gamma" => "Γ",
        "Lambda" => "Λ",
        "Sigma" => "Σ",
        "Omega" => "Ω",
        "times" => "×",
        "cdot" => "·",
        "pm" => "±",
        "leq" => "≤",
        "geq" => "≥",
        "neq" => "≠",
        "approx" => "≈",
        "infty" => "∞",
        "rightarrow" => "→",
        "leftarrow" => "←",
        "to" => "→",
        "langle" => "⟨",
        "rangle" => "⟩",
        "Re" => "Re",
        "Im" => "Im",
        "sum" => "∑",
        "prod" => "∏",
        "sqrt" => "√",
        _ => return None,
    })
}

pub fn inline_text(source: &str) -> String {
    inline_node(&parse(source))
}

fn inline_node(node: &MathNode) -> String {
    match node {
        MathNode::Row(nodes) => nodes.iter().map(inline_node).collect(),
        MathNode::Text(value) => value.clone(),
        MathNode::Fraction(top, bottom) => {
            format!("({})⁄({})", inline_node(top), inline_node(bottom))
        }
        MathNode::Hat(value) => format!("{}\u{302}", inline_node(value)),
        MathNode::Scripts { base, sub, sup } => {
            let mut value = inline_node(base);
            if let Some(sub) = sub {
                let raw = inline_node(sub);
                value.push_str(&convert_script(&raw, false).unwrap_or_else(|| format!("₍{raw}₎")));
            }
            if let Some(sup) = sup {
                let raw = inline_node(sup);
                value.push_str(&convert_script(&raw, true).unwrap_or_else(|| format!("⁽{raw}⁾")));
            }
            value
        }
    }
}

fn convert_script(value: &str, superscript: bool) -> Option<String> {
    value
        .chars()
        .map(|ch| {
            let table = if superscript {
                "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ⁿⁱʲᵏᵐ"
            } else {
                "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₙᵢⱼₖₘ"
            };
            let keys = "0123456789+-=()nijkm";
            keys.chars()
                .position(|key| key == ch)
                .and_then(|index| table.chars().nth(index))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fraction_scripts_and_hat() {
        let tree = parse(r"\frac{\langle \hat{s}_i,x\rangle}{\|\hat{s}_j\|_2+\epsilon}");
        assert!(matches!(tree, MathNode::Row(_)));
        let text = format!("{tree:?}");
        assert!(text.contains("Fraction") && text.contains("Scripts") && text.contains("Hat"));
    }

    #[test]
    fn creates_readable_inline_formula() {
        let text = inline_text(r"h_{m,c} + \lambda x^2");
        assert!(text.contains('λ'));
        assert!(!text.contains('\\'));
    }

    #[test]
    fn deep_groups_scripts_and_command_chains_fall_back_to_original_text() {
        for prefix in ["{", "x^{", r"\hat", r"\frac", r"\left"] {
            let source = format!("{}!", prefix.repeat(10_000));
            assert_eq!(inline_text(&source), source);
        }
        assert_eq!(inline_text(r"\frac{1}{x^2}"), "(1)⁄(x²)");
    }
}
