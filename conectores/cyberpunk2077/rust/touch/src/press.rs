//! Apertar um botão: o mesmo que o jogo faz quando se clica nele.

use mb_cyberpunk_call::{Arg, Held, Inside};
use mb_cyberpunk_rtti::names::cname;

use crate::ink::{Action, Button, Classes, object};

fn ask(inside: &Inside, object: u64, name: &str) -> Result<Held, String> {
    inside.call(object, name, &[])?.value()
}

fn yes(inside: &Inside, object: u64, name: &str) -> Result<bool, String> {
    Ok(ask(inside, object, name)?.is_true())
}

/// Uma animação de botão. Não ter é normal.
pub fn animate(inside: &Inside, control: Option<&Held>, name: &str) {
    if let Some(c) = control.and_then(Held::object) {
        let _ = inside.call(c, name, &[]);
    }
}

/// O jogo aceitaria o clique agora?
fn usable(inside: &Inside, controller: u64, b: &Button) -> Result<bool, String> {
    if yes(inside, controller, "IsInteractivityBlocked")? {
        return Ok(false);
    }
    match &b.action {
        Action::Wake => return Ok(true),
        Action::Back => {}
        Action::Key { keypad } => {
            if !yes(inside, object(keypad)?, "CanHandleClickAction")? {
                return Ok(false);
            }
        }
        Action::Execute(c) => {
            let c = object(c)?;
            if !yes(inside, c, "CanExecuteAction")?
                || ask(inside, c, "GetActions")?.items().is_empty()
            {
                return Ok(false);
            }
        }
        Action::Thumbnail(_) => {}
        // Do computador.
        _ => {
            let owner = object(&ask(inside, controller, "GetOwnerEntity")?)?;
            let state = object(&ask(inside, owner, "GetDevicePS")?)?;
            if !yes(inside, state, "IsON")? || yes(inside, owner, "IsInSleepMode")? {
                return Ok(false);
            }
        }
    }
    yes(inside, object(&b.widget)?, "IsInteractive")
}

/// Aperta. Falso = o botão não aceita agora.
pub fn press(
    inside: &Inside,
    classes: &Classes,
    player: u64,
    controller: u64,
    b: &Button,
) -> Result<bool, String> {
    if !usable(inside, controller, b)? {
        return Ok(false);
    }
    let control = b.control.as_ref();
    animate(inside, control, "TriggerOnPressAnimations");
    let done = run(inside, classes, player, controller, b);
    // A ação pode ter trocado a tela: o botão antigo não existe mais.
    animate(inside, control, "TriggerOnReleaseAnimations");
    done.map(|()| true)
}

fn run(
    inside: &Inside,
    classes: &Classes,
    player: u64,
    controller: u64,
    b: &Button,
) -> Result<(), String> {
    let widget = object(&b.widget)?;
    let layout = || object(&ask(inside, controller, "GetMainLayoutController")?);
    let send = |event: &Held| {
        let owner = object(&ask(inside, controller, "GetOwnerEntity")?)?;
        inside.call(owner, "QueueEvent", &[Arg::Held(event)])
    };
    match &b.action {
        Action::Execute(_) => {
            let clicked = [Arg::Id(cname("OnExecuteButtonAction"))];
            inside.call(widget, "CallCustomCallback", &clicked)?;
        }
        Action::Key { keypad } => {
            inside.call(
                object(keypad)?,
                "HandleButtonClicked",
                &[Arg::Object(widget)],
            )?;
        }
        Action::Thumbnail(c) => {
            let action = ask(inside, object(c)?, "GetAction")?;
            object(&action)?;
            let args = [Arg::Held(&action), Arg::Object(player)];
            inside.call(controller, "ExecuteAction", &args)?;
        }
        Action::Back => {
            back(|name| inside.call(controller, name, &[]).map(drop))?;
        }
        Action::Wake => {
            let event = inside.create("GoToMenuEvent")?;
            let e = object(&event)?;
            inside.set(e, "menuType", &Arg::Text("MAIN"))?;
            inside.set(e, "wakeUp", &Arg::Bool(true))?;
            send(&event)?;
        }
        Action::Menu(c) => {
            let id = ask(inside, object(c)?, "GetMenuID")?;
            inside.call(controller, "GoToMenu", &[Arg::Held(&id)])?;
        }
        Action::Document(c) => {
            inside.call(controller, "OpenDocument", &[Arg::Object(object(c)?)])?;
        }
        Action::Hide(name) => {
            inside.call(layout()?, name, &[])?;
        }
        Action::Banner(c) => {
            let data = ask(inside, object(c)?, "GetBannerData")?;
            let args = [Arg::Object(controller), Arg::Held(&data)];
            inside.call(layout()?, "ShowFullBanner", &args)?;
        }
        Action::Link(c) => {
            let address = ask(inside, object(c)?, "GetLinkAddress")?;
            if address.text().is_none_or(|t| t.is_empty()) {
                return Ok(());
            }
            match page(inside, classes, widget)? {
                // A página avisa quem a abriu: é por ali que as missões ficam sabendo.
                Some(page) => {
                    let page = object(&page)?;
                    inside.set(page, "lastClickedLinkAddress", &Arg::Held(&address))?;
                    let pressed = [Arg::Id(cname("OnLinkPressed"))];
                    inside.call(page, "CallCustomCallback", &pressed)?;
                }
                None => {
                    let browser = object(&ask(inside, layout()?, "GetInternetController")?)?;
                    inside.call(browser, "LoadWebPage", &[Arg::Held(&address)])?;
                }
            }
        }
    }
    Ok(())
}

/// Um nível acima, como o clique do jogo (`OnReturnCallback`). O evento `RequestBreadCrumbBarUpdateEvent` não serve: ele
/// apaga todos os níveis.
fn back(mut call: impl FnMut(&str) -> Result<(), String>) -> Result<(), String> {
    call("GoUp")?;
    call("ResolveBreadcrumbLevel")
}

/// A página da internet em que uma peça está.
fn page(inside: &Inside, classes: &Classes, widget: u64) -> Result<Option<Held>, String> {
    let mut at = ask(inside, widget, "GetParentWidget")?;
    for _ in 0..32 {
        let Some(w) = at.object() else { break };
        let control = ask(inside, w, "GetController")?;
        if let Some(c) = control.object()
            && classes.of(inside, c).is_some_and(|c| c.page)
        {
            return Ok(Some(control));
        }
        at = ask(inside, w, "GetParentWidget")?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voltar_sobe_um_nivel_so() {
        // Um terminal: a lista de aparelhos, um aparelho e uma página dele.
        let mut levels = vec!["devices", "device", "page"];
        let mut shown = "page";
        for expected in ["device", "devices", "", ""] {
            back(|name| {
                match name {
                    "GoUp" => drop(levels.pop()),
                    "ResolveBreadcrumbLevel" => shown = levels.last().copied().unwrap_or(""),
                    _ => return Err(format!("o terminal não tem {name}")),
                }
                Ok(())
            })
            .unwrap();
            assert_eq!(shown, expected);
        }
    }

    #[test]
    fn voltar_que_falha_nao_redesenha() {
        let mut calls = Vec::new();
        let done = back(|name| {
            calls.push(name.to_owned());
            Err("tela desmontada".into())
        });
        assert!(done.is_err());
        assert_eq!(calls, ["GoUp"]);
    }
}
