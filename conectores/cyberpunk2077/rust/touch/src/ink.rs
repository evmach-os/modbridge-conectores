//! O que há para tocar numa tela: os botões e as listas que o jogo desenhou nela.
//!
//! Uma tela tem centenas de peças, e perguntar por todas de uma vez faria o jogo engasgar: [`Walk`] vai aos poucos, um
//! pedaço por quadro.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use mb_cyberpunk_call::{Arg, Held, Inside};
use mb_cyberpunk_rtti::names::cname;

use mb_vr_hands::touch::glass::Rect;

const MAX_PIECES: usize = 4096;
const MAX_DEPTH: usize = 32;

/// O papel de uma peça, pela classe do controlador dela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Other,
    Scroll,
    Keypad,
    /// Botão com uma ação do aparelho: comprar, andar do elevador, abrir a porta.
    Action,
    /// Miniatura de outro aparelho, num terminal.
    Thumbnail,
    Terminal,
    Menu,
    Document,
    OpenDocument,
    Banner,
    OpenBanner,
    Link,
}

/// O que interessa de uma classe do jogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Class {
    pub role: Role,
    /// Peça com outras dentro.
    pub compound: bool,
    pub scroll_area: bool,
    /// Tem as animações de botão.
    pub animated: bool,
    /// Produto de máquina de venda.
    pub product: bool,
    /// Componente que mostra uma tela no mundo.
    pub screen: bool,
    pub device: bool,
    /// O painel de um andar, que chama o elevador.
    pub floor: bool,
    /// Controlador da tela de um aparelho.
    pub panel: bool,
    pub computer: bool,
    pub vending: bool,
    /// Página da internet do jogo.
    pub page: bool,
}

impl Class {
    fn new(lineage: &[String]) -> Self {
        let is = |name: &str| lineage.iter().any(|n| n == name);
        const ROLES: [(&str, Role); 11] = [
            ("inkScrollController", Role::Scroll),
            ("KeypadDeviceController", Role::Keypad),
            ("DeviceActionWidgetControllerBase", Role::Action),
            ("DeviceThumbnailWidgetControllerBase", Role::Thumbnail),
            ("TerminalMainLayoutWidgetController", Role::Terminal),
            ("ComputerMenuButtonController", Role::Menu),
            ("ComputerDocumentThumbnailWidgetController", Role::Document),
            ("ComputerDocumentWidgetController", Role::OpenDocument),
            ("ComputerBannerWidgetController", Role::Banner),
            ("ComputerFullBannerWidgetController", Role::OpenBanner),
            ("LinkController", Role::Link),
        ];
        // Da classe mais específica para a mais geral.
        let role = lineage
            .iter()
            .find_map(|n| ROLES.iter().find(|(name, _)| n == name));
        Self {
            role: role.map_or(Role::Other, |(_, r)| *r),
            compound: is("inkCompoundWidget"),
            scroll_area: is("inkScrollAreaWidget"),
            animated: is("DeviceButtonLogicControllerBase"),
            product: is("ImageActionButtonLogicController"),
            screen: is("WorldWidgetComponent"),
            device: is("Device"),
            floor: is("ElevatorFloorTerminal"),
            panel: is("DeviceInkGameControllerBase"),
            computer: is("ComputerInkGameController"),
            vending: is("VendingMachineInkGameController"),
            page: is("WebPage"),
        }
    }
}

/// As classes já vistas, para não perguntar de novo.
#[derive(Default)]
pub struct Classes(RefCell<HashMap<u64, Class>>);

impl Classes {
    pub fn of(&self, inside: &Inside, object: u64) -> Option<Class> {
        let rtti = &inside.game().rtti;
        let class = rtti.class_of(object)?;
        if let Some(c) = self.0.borrow().get(&class) {
            return Some(*c);
        }
        let new = Class::new(&rtti.lineage(class));
        self.0.borrow_mut().insert(class, new);
        Some(new)
    }
}

/// A ação de um botão. Os objetos são referências fracas: a peça pode sumir a qualquer quadro.
pub enum Action {
    /// O aviso que o próprio clique dispara.
    Execute(Held),
    Key {
        keypad: Rc<Held>,
    },
    Thumbnail(Held),
    /// Volta um nível num terminal.
    Back,
    Wake,
    Menu(Held),
    Document(Held),
    Banner(Held),
    Link(Held),
    /// Fecha algo do computador: a função da tela dele que faz isso.
    Hide(&'static str),
}

pub struct Button {
    pub widget: Held,
    /// A parte visível.
    pub area: Rect,
    pub action: Action,
    /// Quem tem as animações, se tiver.
    pub control: Option<Held>,
    pub product: bool,
}

/// Uma lista que rola para cima e para baixo.
pub struct List {
    pub control: Held,
    pub area: Rect,
    /// Medidas da tela por volta inteira da lista (a posição dela vai de 0 a 1).
    pub travel: f32,
}

#[derive(Default)]
pub struct Tree {
    /// Na ordem em que o jogo desenha: o último fica por cima.
    pub buttons: Vec<Button>,
    pub lists: Vec<List>,
    pub pieces: usize,
    /// Uma peça que não deu para ler. As outras valem.
    pub problem: Option<String>,
}

impl Tree {
    pub fn button(&self, at: [f32; 2]) -> Option<usize> {
        self.buttons.iter().rposition(|b| b.area.contains(at))
    }

    pub fn list(&self, at: [f32; 2]) -> Option<&List> {
        self.lists.iter().rfind(|l| l.area.contains(at))
    }

    /// O jogo mudou a resolução da tela, como faz quando se chega perto: tudo muda junto, a partir do canto.
    pub fn resize(&mut self, by: f32) {
        for list in &mut self.lists {
            list.area = list.area.scaled(by);
            list.travel *= by;
        }
        for button in &mut self.buttons {
            button.area = button.area.scaled(by);
        }
    }

    /// Os mesmos botões e listas, nos mesmos lugares?
    pub fn same(&self, other: &Self) -> bool {
        self.pieces == other.pieces
            && self.buttons.len() == other.buttons.len()
            && self.lists.len() == other.lists.len()
            && self
                .buttons
                .iter()
                .zip(&other.buttons)
                .all(|(a, b)| a.area == b.area && a.widget.object() == b.widget.object())
            && self
                .lists
                .iter()
                .zip(&other.lists)
                .all(|(a, b)| a.area == b.area && a.travel == b.travel)
    }

    pub fn is_empty(&self) -> bool {
        self.buttons.is_empty() && self.lists.is_empty()
    }
}

/// Como uma peça aparece, somadas as de cima.
#[derive(Clone, Copy)]
struct Place {
    shown: bool,
    /// `None` = girada: não dá para saber o retângulo.
    scale: Option<[f32; 2]>,
    clip: Option<Rect>,
}

/// Onde as peças estão. Vale por uma olhada: guarda o que já perguntou.
#[derive(Default)]
pub struct Places(HashMap<u64, Place>);

pub fn object(held: &Held) -> Result<u64, String> {
    held.object().ok_or_else(|| "a peça sumiu da tela".into())
}

fn pair(held: &Held) -> [f32; 2] {
    let v = held.floats();
    [0, 1].map(|i| v.get(i).copied().unwrap_or(0.0))
}

fn ask(inside: &Inside, object: u64, name: &str) -> Result<Held, String> {
    inside.call(object, name, &[])?.value()
}

/// A peça que uma propriedade de um controlador aponta. Há um tipo de referência para cada tipo de peça, e todos guardam a
/// peça no mesmo campo; a função `Get` do jogo só aceita o mais geral.
fn referred(inside: &Inside, control: u64, name: &str) -> Result<Held, String> {
    inside.field(&inside.get(control, name)?, "widget")
}

impl Places {
    fn place(
        &mut self,
        inside: &Inside,
        classes: &Classes,
        widget: u64,
        depth: usize,
    ) -> Result<Place, String> {
        if let Some(p) = self.0.get(&widget) {
            return Ok(*p);
        }
        if depth > MAX_DEPTH {
            return Err("peças demais uma dentro da outra".into());
        }
        let parent = ask(inside, widget, "GetParentWidget")?.object();
        let mut place = match parent {
            Some(p) => self.place(inside, classes, p, depth + 1)?,
            None => Place {
                shown: true,
                scale: Some([1.0; 2]),
                clip: None,
            },
        };
        place.shown = place.shown
            && ask(inside, widget, "IsVisible")?.is_true()
            && ask(inside, widget, "GetOpacity")?.float() > 0.01;
        if place.shown {
            let shear = pair(&ask(inside, widget, "GetShear")?);
            let turned = ask(inside, widget, "GetRotation")?.float().abs() > 0.01
                || shear[0].abs() + shear[1].abs() > 0.001;
            let own = pair(&ask(inside, widget, "GetScale")?);
            place.scale = place
                .scale
                .filter(|_| !turned)
                .map(|s| [s[0] * own[0], s[1] * own[1]]);
            if classes.of(inside, widget).is_some_and(|c| c.scroll_area)
                && inside.get(widget, "useInternalMask")?.is_true()
            {
                let own = rect(inside, classes, widget, parent, place.scale)?;
                let own = own.unwrap_or(Rect::EMPTY);
                place.clip = Some(place.clip.map_or(own, |c| c.within(&own)));
            }
        }
        self.0.insert(widget, place);
        Ok(place)
    }

    pub fn shown(&mut self, inside: &Inside, c: &Classes, widget: u64) -> Result<bool, String> {
        Ok(self.place(inside, c, widget, 0)?.shown)
    }

    /// A parte visível de uma peça. `None` = escondida, girada ou sem tamanho.
    pub fn area(
        &mut self,
        inside: &Inside,
        classes: &Classes,
        widget: u64,
    ) -> Result<Option<Rect>, String> {
        let place = self.place(inside, classes, widget, 0)?;
        if !place.shown {
            return Ok(None);
        }
        let parent = ask(inside, widget, "GetParentWidget")?.object();
        let own = rect(inside, classes, widget, parent, place.scale)?;
        Ok(own.map(|r| place.clip.map_or(r, |c| c.within(&r))))
    }
}

fn rect(
    inside: &Inside,
    classes: &Classes,
    widget: u64,
    parent: Option<u64>,
    scale: Option<[f32; 2]>,
) -> Result<Option<Rect>, String> {
    let compound = |p: &u64| classes.of(inside, *p).is_some_and(|c| c.compound);
    let (Some(parent), Some(scale)) = (parent.filter(compound), scale) else {
        return Ok(None);
    };
    let me = [Arg::Object(widget)];
    // O tamanho pedido pela peça costuma ser zero: quem sabe o de verdade é quem a arruma.
    let size = pair(&inside.call(parent, "GetChildSize", &me)?.value()?);
    let min = inside.call_static("inkWidgetUtils", "LocalToGlobal", &me)?;
    let min = pair(&min.value()?);
    let size = [size[0] * scale[0], size[1] * scale[1]];
    Ok((size[0] > 0.0 && size[1] > 0.0).then(|| Rect {
        min,
        max: [min[0] + size[0], min[1] + size[1]],
    }))
}

struct Piece {
    widget: Held,
    keypad: Option<Rc<Held>>,
    depth: usize,
    /// `Some` = a peça já foi vista: faltam os filhos, do primeiro número até antes do segundo.
    children: Option<(i64, i64)>,
}

/// Uma olhada pela tela, em partes.
pub struct Walk {
    waiting: Vec<Piece>,
    places: Places,
    tree: Tree,
    /// A parte principal da tela, quando é um computador.
    computer: Option<Held>,
    /// O que acorda o computador, se ele dorme.
    asleep: Option<Held>,
    keys: Vec<u64>,
}

impl Walk {
    /// `root` e `controller` são a peça de cima e o controlador da tela.
    pub fn start(
        inside: &Inside,
        classes: &Classes,
        root: Held,
        controller: u64,
    ) -> Result<Self, String> {
        let mut walk = Self {
            waiting: Vec::new(),
            places: Places::default(),
            tree: Tree::default(),
            computer: None,
            asleep: None,
            keys: Vec::new(),
        };
        if classes.of(inside, controller).is_some_and(|c| c.computer) {
            let layout = ask(inside, controller, "GetMainLayoutController")?;
            let owner = ask(inside, controller, "GetOwnerEntity")?;
            let owner = owner.object().ok_or("um computador sem dono")?;
            if ask(inside, owner, "IsInSleepMode")?.is_true() {
                // Dormindo, a tela inteira o acorda.
                let slot = layout
                    .object()
                    .map(|l| referred(inside, l, "screenSaverSlot"));
                let slot = slot.transpose()?.filter(|s| s.object().is_some());
                walk.asleep = Some(slot.unwrap_or(root));
                return Ok(walk);
            }
            walk.computer = layout.object().is_some().then_some(layout);
        }
        let digits = ('0'..='9').map(|d| cname(&d.to_string()));
        walk.keys = digits
            .chain(["Cancel", "AuthorizeUser"].map(cname))
            .collect();
        walk.waiting.push(Piece {
            widget: root,
            keypad: None,
            depth: 0,
            children: None,
        });
        Ok(walk)
    }

    /// Continua até `deadline`. Devolve o que achou quando acabar.
    pub fn go(
        &mut self,
        inside: &Inside,
        classes: &Classes,
        deadline: Instant,
    ) -> Result<Option<Tree>, String> {
        if let Some(all) = self.asleep.take() {
            self.button(inside, classes, all, Action::Wake, None, false)?;
        }
        while let Some(mut piece) = self.waiting.pop() {
            if let Some((next, count)) = piece.children {
                // Um filho por vez: há listas com centenas. O primeiro sai primeiro.
                let Some(parent) = piece.widget.object().filter(|_| next < count) else {
                    continue;
                };
                let child = inside.call(parent, "GetWidgetByIndex", &[Arg::Int(next)]);
                let child = child.and_then(|c| c.value());
                let (keypad, depth) = (piece.keypad.clone(), piece.depth + 1);
                piece.children = Some((next + 1, count));
                self.waiting.push(piece);
                match child {
                    Ok(widget) => self.waiting.push(Piece {
                        widget,
                        keypad,
                        depth,
                        children: None,
                    }),
                    Err(e) => self.tree.problem = Some(e),
                }
                continue;
            }
            self.tree.pieces += 1;
            if self.tree.pieces > MAX_PIECES {
                return Err("tela com peças demais".into());
            }
            if let Err(e) = self.piece(inside, classes, piece) {
                self.tree.problem = Some(e);
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
        }
        if let Some(layout) = self.computer.take().and_then(|l| l.object()) {
            let close = ask(inside, layout, "GetWindowCloseButton")?;
            self.button(
                inside,
                classes,
                close,
                Action::Hide("HideWindow"),
                None,
                false,
            )?;
        }
        Ok(Some(std::mem::take(&mut self.tree)))
    }

    fn piece(&mut self, inside: &Inside, classes: &Classes, piece: Piece) -> Result<(), String> {
        let Some(at) = piece.widget.object() else {
            return Ok(());
        };
        if piece.depth > MAX_DEPTH || !self.places.shown(inside, classes, at)? {
            return Ok(());
        }
        let mut keypad = piece.keypad;
        let control = ask(inside, at, "GetController")?;
        // Antes do controlador: o de uma tecla é de botão de ação, mas sem ação nenhuma.
        if let Some(keypad) = &keypad
            && self.keys.contains(&ask(inside, at, "GetName")?.id())
            && ask(inside, at, "IsInteractive")?.is_true()
        {
            let keypad = keypad.clone();
            let action = Action::Key { keypad };
            return self.button(inside, classes, piece.widget, action, Some(control), false);
        }
        if let Some(c) = control.object() {
            let class = classes.of(inside, c).ok_or("controlador sem classe")?;
            if class.role == Role::Keypad {
                keypad = Some(Rc::new(control));
            } else if self.control(inside, classes, at, control, class)? {
                return Ok(());
            }
        }
        if classes.of(inside, at).is_some_and(|c| c.compound) {
            let count = ask(inside, at, "GetNumChildren")?.int();
            if count > 0 {
                self.waiting.push(Piece {
                    keypad,
                    children: Some((0, count.min(MAX_PIECES as i64))),
                    ..piece
                });
            }
        }
        Ok(())
    }

    /// Verdadeiro = o que há dentro desta peça não interessa.
    fn control(
        &mut self,
        inside: &Inside,
        classes: &Classes,
        widget: u64,
        control: Held,
        class: Class,
    ) -> Result<bool, String> {
        let c = object(&control)?;
        // O botão às vezes é outra peça, dentro desta.
        let me = || {
            inside.make(
                control_type(inside, "whandle:inkWidget")?,
                &Arg::Object(widget),
            )
        };
        let or_me = |target: Held| match target.object() {
            Some(_) => Ok(target),
            None => me(),
        };
        match class.role {
            Role::Scroll => {
                self.list(inside, classes, control)?;
                return Ok(false);
            }
            Role::Terminal => {
                let back = ask(inside, c, "GetReturnButton")?;
                self.button(inside, classes, back, Action::Back, None, false)?;
                return Ok(false);
            }
            Role::Action | Role::Thumbnail => {
                let target = or_me(inside.get(c, "targetWidget")?)?;
                let own = ask(inside, widget, "GetController")?;
                let action = if class.role == Role::Action {
                    Action::Execute(control)
                } else {
                    Action::Thumbnail(control)
                };
                let own = class.animated.then_some(own);
                self.button(inside, classes, target, action, own, class.product)?;
                return Ok(true);
            }
            _ => {}
        }
        if self.computer.is_none() {
            return Ok(false);
        }
        let mut other = |action, target| self.button(inside, classes, target, action, None, false);
        match class.role {
            Role::Menu => other(
                Action::Menu(control),
                or_me(inside.get(c, "targetWidget")?)?,
            )?,
            Role::Document => other(
                Action::Document(control),
                or_me(inside.get(c, "targetWidget")?)?,
            )?,
            Role::Banner => other(
                Action::Banner(control),
                or_me(referred(inside, c, "bannerButtonWidget")?)?,
            )?,
            Role::Link => other(Action::Link(control), me()?)?,
            Role::OpenBanner => {
                let close = referred(inside, c, "closeButtonWidget")?;
                other(Action::Hide("HideFullBanner"), close)?;
                return Ok(false);
            }
            Role::OpenDocument => {
                let kind = ask(inside, c, "GetDocumentType")?;
                let mail = inside.enum_name(&kind).is_some_and(|n| n == "MAIL");
                let close = referred(inside, c, "closeButtonWidget")?;
                let hide = if mail { "HideMails" } else { "HideFiles" };
                other(Action::Hide(hide), close)?;
                return Ok(false);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn button(
        &mut self,
        inside: &Inside,
        classes: &Classes,
        widget: Held,
        action: Action,
        control: Option<Held>,
        product: bool,
    ) -> Result<(), String> {
        let Some(at) = widget.object() else {
            return Ok(());
        };
        if let Some(area) = self.places.area(inside, classes, at)? {
            self.tree.buttons.push(Button {
                widget,
                area,
                action,
                control: control.filter(|c| c.object().is_some()),
                product,
            });
        }
        Ok(())
    }

    fn list(&mut self, inside: &Inside, classes: &Classes, control: Held) -> Result<(), String> {
        let c = object(&control)?;
        let direction = inside.get(c, "direction")?;
        if inside.enum_name(&direction).is_none_or(|n| n != "Vertical") {
            return Ok(());
        }
        let content = pair(&inside.get(c, "contentSize")?)[1];
        let view = pair(&inside.get(c, "viewportSize")?)[1];
        let hidden = content - view;
        let area = referred(inside, c, "ScrollArea")?;
        let Some(area) = area.object().filter(|_| hidden > 1.0 && view > 0.0) else {
            return Ok(());
        };
        let scale = self.places.place(inside, classes, area, 0)?.scale;
        let area = self.places.area(inside, classes, area)?;
        if let (Some(area), Some([_, y])) = (area, scale) {
            self.tree.lists.push(List {
                control,
                area,
                travel: hidden * y,
            });
        }
        Ok(())
    }
}

fn control_type(inside: &Inside, name: &str) -> Result<mb_cyberpunk_call::value::Type, String> {
    inside
        .ty(name)
        .ok_or_else(|| format!("o jogo não tem o tipo {name}"))
}

/// Uma referência fraca ao mesmo objeto.
pub fn weak(inside: &Inside, held: &Held, class: &str) -> Result<Held, String> {
    let ty = control_type(inside, &format!("whandle:{class}"))?;
    inside.make(ty, &Arg::Held(held))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_classe_mais_especifica_manda() {
        let class =
            |names: &[&str]| Class::new(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        let product = class(&[
            "ImageActionButtonLogicController",
            "DeviceActionWidgetControllerBase",
            "DeviceButtonLogicControllerBase",
            "inkWidgetLogicController",
        ]);
        assert_eq!(product.role, Role::Action);
        assert!(product.product && product.animated && !product.compound);
        let area = class(&["inkScrollAreaWidget", "inkCompoundWidget", "inkWidget"]);
        assert!(area.scroll_area && area.compound && area.role == Role::Other);
    }
}
