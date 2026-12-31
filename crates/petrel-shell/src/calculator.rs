// SPDX-License-Identifier: GPL-3.0-or-later
//! The calculator: what was typed, and what it comes to.

const LONGEST: usize = 40;

#[derive(Default)]
pub struct Calculator {
    typed: String,
    /// The line above is a finished result: a digit starts anew, an operator goes on from it.
    done: bool,
}

fn operator(c: char) -> bool {
    matches!(c, '+' | '−' | '×' | '÷')
}

impl Calculator {
    pub fn typed(&self) -> &str {
        &self.typed
    }

    /// The result so far, unless there is nothing to work out.
    pub fn result(&self) -> Option<String> {
        if self.done || !self.typed.chars().skip(1).any(operator) {
            return None;
        }
        Some(match evaluate(&self.typed)? {
            value if value.is_finite() => written(value),
            _ => "Not a number".to_owned(),
        })
    }

    pub fn press(&mut self, key: char) {
        match key {
            'C' => self.typed.clear(),
            '<' => {
                self.typed.pop();
            }
            '=' => {
                if let Some(value) = evaluate(&self.typed).filter(|value| value.is_finite()) {
                    self.typed = written(value);
                    self.done = true;
                }
                return;
            }
            _ if self.done && !operator(key) => {
                self.typed.clear();
                self.add(key);
            }
            _ => self.add(key),
        }
        self.done = false;
    }

    /// Adds only what can stand there, so that wrong input cannot be typed.
    fn add(&mut self, key: char) {
        if self.typed.chars().count() >= LONGEST {
            return;
        }
        let last = self.typed.chars().last();
        let open = self.typed.matches('(').count() > self.typed.matches(')').count();
        let after_value = last.is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ')'));
        match key {
            '0'..='9' if last != Some(')') => {}
            '.' => {
                let number = self.typed.rsplit(|c: char| !c.is_ascii_digit() && c != '.');
                let number = number.into_iter().next().unwrap_or("");
                if number.contains('.') || last == Some(')') {
                    return;
                }
                if number.is_empty() {
                    self.typed.push('0');
                }
            }
            '(' if !after_value => {}
            ')' if open && after_value => {}
            '−' if last.is_none() || last == Some('(') => {}
            _ if operator(key) && after_value => {}
            _ if operator(key) && last.is_some_and(operator) && self.typed.chars().count() > 1 => {
                self.typed.pop(); // the last one counts
                if self.typed.ends_with('(') {
                    return;
                }
            }
            _ => return,
        }
        self.typed.push(key);
    }
}

fn evaluate(text: &str) -> Option<f64> {
    // What is still open at the end does not count yet.
    let text = text.trim_end_matches(|c| operator(c) || c == '(');
    let mut rest: Vec<char> = text.chars().rev().collect();
    let value = sum(&mut rest);
    rest.is_empty().then_some(value?)
}

fn sum(rest: &mut Vec<char>) -> Option<f64> {
    let mut value = product(rest)?;
    while let Some(sign @ ('+' | '−')) = rest.last().copied() {
        rest.pop();
        let next = product(rest)?;
        value = if sign == '+' {
            value + next
        } else {
            value - next
        };
    }
    Some(value)
}

fn product(rest: &mut Vec<char>) -> Option<f64> {
    let mut value = number(rest)?;
    while let Some(sign @ ('×' | '÷')) = rest.last().copied() {
        rest.pop();
        let next = number(rest)?;
        value = if sign == '×' {
            value * next
        } else {
            value / next
        };
    }
    Some(value)
}

fn number(rest: &mut Vec<char>) -> Option<f64> {
    match rest.last()? {
        '−' => {
            rest.pop();
            number(rest).map(|value| -value)
        }
        '(' => {
            rest.pop();
            let value = sum(rest)?;
            // A bracket that was not closed yet ends with the line.
            matches!(rest.pop(), Some(')') | None).then_some(value)
        }
        _ => {
            let mut digits = String::new();
            while let Some(c) = rest.pop_if(|c| c.is_ascii_digit() || matches!(c, '.' | 'e')) {
                digits.push(c);
                if c == 'e'
                    && let Some(sign) = rest.pop_if(|c| *c == '−')
                {
                    digits.push(if sign == '−' { '-' } else { '+' });
                }
            }
            digits.parse().ok()
        }
    }
}

/// Ten digits, which hides the rounding of binary fractions.
fn written(value: f64) -> String {
    let size = value.abs();
    if size != 0.0 && !(1e-6..1e12).contains(&size) {
        let text = format!("{value:.8e}");
        let (digits, power) = text.split_once('e').unwrap_or((&text, "0"));
        let digits = digits.trim_end_matches('0').trim_end_matches('.');
        return format!("{digits}e{power}").replace('-', "−");
    }
    let whole = if size < 1.0 {
        1
    } else {
        size.log10() as usize + 1
    };
    let text = format!("{value:.*}", 12_usize.saturating_sub(whole).min(10));
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    if text == "-0" { "0" } else { text }.replace('-', "−")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(keys: &str) -> Calculator {
        let mut calculator = Calculator::default();
        keys.chars().for_each(|key| calculator.press(key));
        calculator
    }

    #[test]
    fn works_out() {
        for (keys, result) in [
            ("2+3×4=", "14"),
            ("(2+3)×4=", "20"),
            ("0.1+0.2=", "0.3"),
            ("10÷4=", "2.5"),
            ("7−9=", "−2"),
            ("−3×2=", "−6"),
            ("2÷3=", "0.6666666667"),
            ("999999999999×10=", "1e13"),
            ("100=", "100"),
            ("12−5−3=", "4"),
            ("8÷4÷2=", "1"),
            ("2×(3+4=", "14"),
        ] {
            assert_eq!(after(keys).typed(), result, "{keys}");
        }
    }

    #[test]
    fn goes_on_after_a_result() {
        assert_eq!(after("2+3=×2=").typed(), "10");
        assert_eq!(after("2+3=7").typed(), "7");
        assert_eq!(after("999999999999×10=+1=").typed(), "1e13");
    }

    #[test]
    fn shows_the_result_while_typing() {
        assert_eq!(after("2+").result().as_deref(), Some("2"));
        assert_eq!(after("2+5").result().as_deref(), Some("7"));
        assert_eq!(after("5").result(), None);
        assert_eq!(after("5÷0").result().as_deref(), Some("Not a number"));
        assert_eq!(after("5÷0=").typed(), "5÷0");
    }

    #[test]
    fn takes_only_what_can_stand_there() {
        assert_eq!(after("+×÷)").typed(), "");
        assert_eq!(after("5+×3").typed(), "5×3");
        assert_eq!(after("1..5.2").typed(), "1.52");
        assert_eq!(after(".5").typed(), "0.5");
        assert_eq!(after("−+").typed(), "−");
        assert_eq!(after("12<<<").typed(), "");
        assert_eq!(after(&"1".repeat(60)).typed().len(), LONGEST);
    }
}
