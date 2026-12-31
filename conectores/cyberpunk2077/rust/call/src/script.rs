//! Uma linha de texto que vira uma ação no jogo. É do console de desenvolvimento: serve para experimentar funções sem
//! recompilar, e não está na versão publicada.
//!
//! ```text
//! jogador                                  o objeto do jogador
//! $a = jogador.GetWorldPosition()          chama e guarda
//! $a.X                                     lê um campo
//! jogador.nome = 1.5                       escreve uma propriedade
//! sistema(gameTransactionSystem)           um sistema da partida
//! GameInstance::GetTimeSystem()            função estática
//! global("GetPlayer;GameInstance")         função global
//! novo(Vector4, X: 1.0, Y: 2.0)            uma estrutura
//! objeto(AIMoveToCommand, ignoreNavigation: nao)   um objeto novo, com propriedades
//! lista(CRUID, 1, 2)                       um vetor
//! saida($a)                                um parâmetro de saída que já entra com o valor
//! variante($a)                             um `Variant` com o valor
//! ? NPCPuppet attitude                     funções da classe que têm isto no nome
//! ?                                        todas as funções do jogo (leva alguns segundos)
//! ```
//!
//! Valores: `1`, `1.5`, `sim`, `nao`, `"texto"`, `n"CName"`, `t"Character.Judy"`, `nada`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::rc::Rc;

use mb_cyberpunk_rtti::names::{cname, tweak_id};

use crate::inside::{Arg, Inside, Reply};
use crate::value::{ARRAY, CLASS, ENUM, HANDLE, Held, WEAK};

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Name(String),
    Tweak(String),
    Int(i64),
    Float(f64),
    Var(String),
    Sign(&'static str),
}

const SIGNS: [&str; 9] = ["::", ".", "(", ")", ",", ":", "=", "?", "-"];

fn tokens(line: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut rest = line.trim_start();
    while let Some(first) = rest.chars().next() {
        let word = |s: &str| {
            s.find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(s.len())
        };
        let quoted = |s: &str| -> Result<(String, usize), String> {
            let end = s[1..].find('"').ok_or("faltam as aspas do fim")?;
            Ok((s[1..=end].to_string(), end + 2))
        };
        let used = if first == '"' {
            let (text, n) = quoted(rest)?;
            out.push(Token::Text(text));
            n
        } else if rest.starts_with("n\"") || rest.starts_with("t\"") {
            let (text, n) = quoted(&rest[1..])?;
            out.push(if first == 'n' {
                Token::Name(text)
            } else {
                Token::Tweak(text)
            });
            n + 1
        } else if first == '$' {
            let n = 1 + word(&rest[1..]);
            out.push(Token::Var(rest[1..n].to_string()));
            n
        } else if first.is_ascii_digit() {
            let n = rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(rest.len());
            let text = &rest[..n];
            out.push(if text.contains('.') {
                Token::Float(text.parse().map_err(|_| format!("número: {text}"))?)
            } else {
                Token::Int(text.parse().map_err(|_| format!("número: {text}"))?)
            });
            n
        } else if first.is_alphabetic() || first == '_' {
            let n = word(rest);
            out.push(Token::Word(rest[..n].to_string()));
            n
        } else {
            let sign = SIGNS
                .iter()
                .find(|s| rest.starts_with(**s))
                .ok_or_else(|| format!("não entendi: {rest}"))?;
            out.push(Token::Sign(sign));
            sign.len()
        };
        rest = rest[used..].trim_start();
    }
    Ok(out)
}

/// O que uma expressão vale.
#[derive(Clone, Debug)]
enum Value {
    Nothing,
    Bool(bool),
    Int(i64),
    Float(f64),
    Id(u64),
    Text(String),
    Object(u64),
    /// O valor de volta e os parâmetros de saída.
    Held(Rc<Vec<Held>>),
    /// O valor com que um parâmetro de saída entra.
    Filled(Rc<Vec<Held>>),
}

impl Value {
    fn arg(&self) -> Arg<'_> {
        match self {
            Value::Nothing => Arg::Object(0),
            Value::Bool(b) => Arg::Bool(*b),
            Value::Int(i) => Arg::Int(*i),
            Value::Float(f) => Arg::Float(*f),
            Value::Id(i) => Arg::Id(*i),
            Value::Text(t) => Arg::Text(t),
            Value::Object(o) => Arg::Object(*o),
            Value::Held(h) => Arg::Held(&h[0]),
            Value::Filled(h) => Arg::Filled(&h[0]),
        }
    }

    fn object(&self) -> Option<u64> {
        match self {
            Value::Object(o) => Some(*o),
            Value::Held(h) => h[0].object(),
            _ => None,
        }
    }
}

impl From<Reply> for Value {
    fn from(r: Reply) -> Self {
        let all: Vec<_> = r.value.into_iter().chain(r.outs).collect();
        if all.is_empty() {
            Value::Nothing
        } else {
            Value::Held(all.into())
        }
    }
}

#[derive(Default)]
struct Console {
    vars: HashMap<String, Value>,
}

thread_local! {
    /// Nunca é solto: a thread do jogo termina quando ele fecha, e soltar um objeto do jogo nessa hora o derruba.
    static CONSOLE: RefCell<ManuallyDrop<Console>> = RefCell::default();
}

/// Executa uma linha no console da thread do jogo, que guarda as variáveis entre as chamadas.
pub fn line(inside: &Inside, text: &str) -> Result<String, String> {
    CONSOLE.with_borrow_mut(|c| c.line(inside, text))
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    inside: &'a Inside,
    vars: &'a HashMap<String, Value>,
}

impl Console {
    /// Executa uma linha e devolve o que mostrar.
    fn line(&mut self, inside: &Inside, line: &str) -> Result<String, String> {
        let all = tokens(line)?;
        if let [Token::Sign("?")] = &all[..] {
            return Ok(inside.all_functions().join("\n"));
        }
        if let [Token::Sign("?"), Token::Word(class), rest @ ..] = &all[..] {
            let part = match rest {
                [Token::Word(w)] => w.as_str(),
                _ => "",
            };
            return Ok(inside.functions(class, part)?.join("\n"));
        }
        let (keep, body) = match &all[..] {
            [Token::Var(v), Token::Sign("="), rest @ ..] => (Some(v.clone()), rest),
            all => (None, all),
        };
        let mut p = Parser {
            tokens: body,
            at: 0,
            inside,
            vars: &self.vars,
        };
        let value = p.expression()?;
        if p.at != body.len() {
            return Err(format!("sobrou: {:?}", &body[p.at..]));
        }
        let shown = show(inside, &value);
        if let Some(name) = keep {
            self.vars.insert(name, value);
        }
        Ok(shown)
    }
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn sign(&mut self, s: &str) -> bool {
        let yes = matches!(self.peek(), Some(Token::Sign(t)) if *t == s);
        self.at += usize::from(yes);
        yes
    }

    fn need(&mut self, s: &str) -> Result<(), String> {
        self.sign(s).then_some(()).ok_or(format!("faltou {s}"))
    }

    fn word(&mut self) -> Result<String, String> {
        match self.peek() {
            Some(Token::Word(w)) => {
                let w = w.clone();
                self.at += 1;
                Ok(w)
            }
            other => Err(format!("esperava um nome, veio {other:?}")),
        }
    }

    /// Os valores entre parênteses, com nome ou não.
    fn list(&mut self) -> Result<Vec<(String, Value)>, String> {
        self.need("(")?;
        let mut out = Vec::new();
        while !self.sign(")") {
            if !out.is_empty() {
                self.need(",")?;
            }
            let named = matches!(self.tokens.get(self.at + 1), Some(Token::Sign(":")));
            let name = if named {
                let w = self.word()?;
                self.need(":")?;
                w
            } else {
                String::new()
            };
            out.push((name, self.expression()?));
        }
        Ok(out)
    }

    fn expression(&mut self) -> Result<Value, String> {
        let mut value = self.first()?;
        while self.sign(".") {
            let name = self.word()?;
            let called = matches!(self.peek(), Some(Token::Sign("(")));
            value = if called {
                let args = self.list()?;
                let args: Vec<_> = args.iter().map(|(_, v)| v.arg()).collect();
                let object = value
                    .object()
                    .ok_or(format!("{name}: isto não é um objeto vivo"))?;
                self.inside.call(object, &name, &args)?.into()
            } else if self.sign("=") {
                let new = self.expression()?;
                let object = value.object().ok_or("só escrevo em objetos")?;
                self.inside.set(object, &name, &new.arg())?;
                new
            } else if let Some(object) = value.object() {
                Value::Held(vec![self.inside.get(object, &name)?].into())
            } else if let Value::Held(h) = &value {
                // `$a.saida1`: o primeiro parâmetro de saída.
                let out = name.strip_prefix("saida").and_then(|n| n.parse().ok());
                let from = |i: usize| h.get(i).ok_or("não há tantas saídas");
                match out {
                    Some(i) => {
                        let h = from(i)?;
                        // SAFETY: `h` é um valor vivo do próprio tipo.
                        let copy = unsafe { Held::copy(h.ty(), h.as_ptr()) }?;
                        Value::Held(vec![copy].into())
                    }
                    // `$a.item0`: um item do vetor.
                    None if h[0].ty().kind() == ARRAY => {
                        let i = name.strip_prefix("item").and_then(|n| n.parse().ok());
                        let mut items = h[0].items();
                        let i: usize = i.filter(|i| *i < items.len()).ok_or("use .item0")?;
                        Value::Held(vec![items.swap_remove(i)].into())
                    }
                    // `$a.dentro`: o valor de um `Variant`.
                    None if name == "dentro" => {
                        Value::Held(vec![h[0].inside().ok_or("vazio")?].into())
                    }
                    None => Value::Held(vec![self.inside.field(&h[0], &name)?].into()),
                }
            } else {
                return Err(format!("não dá para ler {name} disto"));
            };
        }
        Ok(value)
    }

    fn first(&mut self) -> Result<Value, String> {
        let token = self.peek().cloned().ok_or("faltou um valor")?;
        self.at += 1;
        Ok(match token {
            Token::Int(i) => Value::Int(i),
            Token::Float(f) => Value::Float(f),
            Token::Text(t) => Value::Text(t),
            Token::Name(n) => Value::Id(cname(&n)),
            Token::Tweak(t) => Value::Id(tweak_id(&t)),
            Token::Var(v) => self
                .vars
                .get(&v)
                .cloned()
                .ok_or(format!("${v} não existe"))?,
            Token::Sign("-") => match self.first()? {
                Value::Int(i) => Value::Int(-i),
                Value::Float(f) => Value::Float(-f),
                _ => return Err("menos o quê?".into()),
            },
            Token::Sign(s) => return Err(format!("não esperava {s}")),
            Token::Word(w) => match w.as_str() {
                "nada" => Value::Nothing,
                "sim" => Value::Bool(true),
                "nao" => Value::Bool(false),
                "jogador" => Value::Object(self.inside.player().ok_or("sem jogador")?),
                "sistema" => {
                    self.need("(")?;
                    let class = self.word()?;
                    self.need(")")?;
                    Value::Object(self.inside.system(&class)?)
                }
                "global" => {
                    let args = self.list()?;
                    let [(_, Value::Text(name)), rest @ ..] = &args[..] else {
                        return Err("global(\"nome\", valores)".into());
                    };
                    let rest: Vec<_> = rest.iter().map(|(_, v)| v.arg()).collect();
                    self.inside.call_global(name, &rest)?.into()
                }
                "objeto" => {
                    self.need("(")?;
                    let class = self.word()?;
                    let fields = self.after_comma()?;
                    let new = self.inside.create(&class)?;
                    let at = new.object().ok_or("o objeto novo não está vivo")?;
                    for (name, value) in &fields {
                        self.inside.set(at, name, &value.arg())?;
                    }
                    Value::Held(vec![new].into())
                }
                "lista" => {
                    self.need("(")?;
                    // `handle:X` não é uma palavra: aceita o nome entre aspas.
                    let inner = match self.peek().cloned() {
                        Some(Token::Text(t)) => {
                            self.at += 1;
                            t
                        }
                        _ => self.word()?,
                    };
                    let mut items = Vec::new();
                    while !self.sign(")") {
                        self.need(",")?;
                        items.push(self.expression()?);
                    }
                    let items: Vec<_> = items.iter().map(Value::arg).collect();
                    Value::Held(vec![self.inside.list(&inner, &items)?].into())
                }
                "saida" => {
                    let args = self.list()?;
                    let [(_, Value::Held(h))] = &args[..] else {
                        return Err("saida(um valor do jogo)".into());
                    };
                    Value::Filled(h.clone())
                }
                "variante" => {
                    let args = self.list()?;
                    let [(_, Value::Held(h))] = &args[..] else {
                        return Err("variante(um valor do jogo)".into());
                    };
                    Value::Held(vec![self.inside.variant(&h[0])?].into())
                }
                "novo" => {
                    self.need("(")?;
                    let class = self.word()?;
                    let fields = self.after_comma()?;
                    let fields: Vec<_> =
                        fields.iter().map(|(n, v)| (n.as_str(), v.arg())).collect();
                    Value::Held(vec![self.inside.structure(&class, &fields)?].into())
                }
                class => {
                    self.need("::")?;
                    let name = self.word()?;
                    let args = self.list()?;
                    let args: Vec<_> = args.iter().map(|(_, v)| v.arg()).collect();
                    self.inside.call_static(class, &name, &args)?.into()
                }
            },
        })
    }

    /// `, nome: valor, ...)`.
    fn after_comma(&mut self) -> Result<Vec<(String, Value)>, String> {
        let mut out = Vec::new();
        while !self.sign(")") {
            self.need(",")?;
            let name = self.word()?;
            self.need(":")?;
            out.push((name, self.expression()?));
        }
        Ok(out)
    }
}

fn show(inside: &Inside, value: &Value) -> String {
    match value {
        Value::Held(all) => all
            .iter()
            .map(|h| show_held(inside, h, 0))
            .collect::<Vec<_>>()
            .join(" ; saída "),
        Value::Object(o) => format!(
            "{} {o:#x}",
            inside.class_name(*o).unwrap_or_else(|| "?".into())
        ),
        other => format!("{other:?}"),
    }
}

fn show_held(inside: &Inside, h: &Held, depth: u8) -> String {
    let ty = h.ty();
    let name = inside.type_name(ty);
    let text = match (ty.kind(), name.as_str()) {
        (HANDLE | WEAK, _) => match h.object() {
            Some(o) => inside.class_name(o).unwrap_or_else(|| "?".into()) + &format!(" {o:#x}"),
            None => "nada".into(),
        },
        (ENUM, _) => {
            let v = h.int();
            let items = inside.game().rtti.enum_items(ty.0).unwrap_or_default();
            let item = items.iter().find(|(_, i)| *i == v);
            format!("{} ({v})", item.map_or("?", |(n, _)| n))
        }
        (ARRAY, _) => {
            let items = h.items();
            let shown = items.iter().take(20);
            let shown: Vec<_> = shown.map(|i| show_held(inside, i, 1)).collect();
            format!("{} itens [{}]", items.len(), shown.join(", "))
        }
        (_, "Bool") => h.is_true().to_string(),
        (_, "Float" | "Double") => h.float().to_string(),
        (_, "String") => format!("{:?}", h.text().unwrap_or_default()),
        (_, "CName") => format!("n{:?}", inside.game().rtti.name(h.id()).unwrap_or_default()),
        (_, "TweakDBID" | "entEntityID") => format!("{:#x}", h.id()),
        (CLASS, _) if depth < 2 => {
            let class = inside.game().rtti.class(ty.0);
            let fields: Vec<_> = class
                .iter()
                .flat_map(|c| &c.properties)
                .take(12)
                .filter_map(|p| {
                    let field = inside.game().rtti.name(p.name)?;
                    let v = inside.field(h, &field).ok()?;
                    Some(format!("{field}: {}", show_held(inside, &v, depth + 1)))
                })
                .collect();
            format!("{{ {} }}", fields.join(", "))
        }
        _ if h.bytes().len() <= 8 => h.int().to_string(),
        _ => format!("{} bytes", h.bytes().len()),
    };
    if depth == 0 {
        format!("{name} {text}")
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separa_a_linha() {
        use Token::*;
        assert_eq!(
            tokens("$a = jogador.Mover(1.5, -2, n\"x y\", \"oi\", sim)").unwrap(),
            [
                Var("a".into()),
                Sign("="),
                Word("jogador".into()),
                Sign("."),
                Word("Mover".into()),
                Sign("("),
                Float(1.5),
                Sign(","),
                Sign("-"),
                Int(2),
                Sign(","),
                Name("x y".into()),
                Sign(","),
                Text("oi".into()),
                Sign(","),
                Word("sim".into()),
                Sign(")"),
            ]
        );
        assert_eq!(
            tokens("A::B(t\"Character.Judy\")").unwrap()[1..4],
            [Sign("::"), Word("B".into()), Sign("(")]
        );
        assert!(tokens("\"sem fim").is_err());
        assert!(tokens("a # b").is_err());
    }

    #[test]
    fn the_end_of_the_thread_never_frees_the_variables() {
        assert!(!std::mem::needs_drop::<RefCell<ManuallyDrop<Console>>>());
        assert!(std::mem::needs_drop::<Console>());
    }
}
