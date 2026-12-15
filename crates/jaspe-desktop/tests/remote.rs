//! Une application hors du bureau, jointe par le protocole d'affichage :
//! `RemoteClient` côté bureau, `jaspe_wire::Remote` côté application,
//! reliés par des canaux et une mémoire que le bureau ne fait que lire.
//! D'abord dans le même fil (chaque appel de l'application fait tourner
//! le bureau), puis dans un autre fil, comme un autre processus.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Env, SCREEN, look, screen, stones};
use jaspe_desktop::{
    DesktopTexts, DeviceEvent, FrameButton, Launched, Layout, RemoteClient, Session, Setup, Shell,
};
use jaspe_geom::{Point, Rect, Size};
use jaspe_raster::{Color, Surface};
use jaspe_theme::Theme;
use jaspe_ui::{Button, Dir, Input};
use jaspe_wire::{App, Event, Lost, Port, Remote, SharedRead, SharedWrite, Step, Transport, Words};

/// Mémoire partagée de l'essai. L'application y écrit ([`Mem`]) ; le
/// bureau n'en reçoit qu'une vue qui ne sait que lire ([`View`]).
type Pixels = Arc<Mutex<Vec<u32>>>;

struct Mem(Pixels);

impl SharedWrite for Mem {
    fn write(&mut self, first: usize, pixels: &[u32]) -> bool {
        let mut all = self.0.lock().unwrap();
        match first
            .checked_add(pixels.len())
            .and_then(|end| all.get_mut(first..end))
        {
            Some(part) => {
                part.copy_from_slice(pixels);
                true
            }
            None => false,
        }
    }
}

struct View(Pixels);

impl SharedRead for View {
    fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    fn read(&self, first: usize, out: &mut [u32]) -> bool {
        let all = self.0.lock().unwrap();
        match first
            .checked_add(out.len())
            .and_then(|end| all.get(first..end))
        {
            Some(part) => {
                out.copy_from_slice(part);
                true
            }
            None => false,
        }
    }
}

/// Côté bureau du lien : ce que la plateforme fournira sur Basalte.
struct ChannelPort {
    calls: Receiver<(Words, Option<View>)>,
    replies: Sender<Words>,
    wake: Sender<()>,
}

impl Port for ChannelPort {
    type Memory = View;

    fn receive(&mut self) -> Option<(Words, Option<View>)> {
        self.calls.try_recv().ok()
    }

    fn reply(&mut self, words: Words) {
        let _ = self.replies.send(words);
    }

    fn signal(&mut self) {
        let _ = self.wake.send(());
    }
}

/// Côté application du lien.
struct ChannelEnd {
    calls: Sender<(Words, Option<View>)>,
    replies: Receiver<Words>,
    wake: Receiver<()>,
}

impl Transport for ChannelEnd {
    type Memory = Mem;

    fn share(&mut self, pixels: usize) -> Result<Mem, Lost> {
        Ok(Mem(Arc::new(Mutex::new(vec![0; pixels]))))
    }

    fn call(&mut self, words: Words, memory: Option<&Mem>) -> Result<Words, Lost> {
        self.calls
            .send((words, memory.map(|m| View(m.0.clone()))))
            .map_err(|_| Lost)?;
        self.replies
            .recv_timeout(Duration::from_secs(20))
            .map_err(|_| Lost)
    }

    fn wait(&mut self) -> Result<(), Lost> {
        self.wake
            .recv_timeout(Duration::from_secs(20))
            .map_err(|_| Lost)
    }
}

/// Le même bout, dans le fil du bureau : chaque appel fait tourner le
/// bureau (`pump`) avant de lire la réponse, et rien n'attend.
struct Pumped<'a> {
    end: ChannelEnd,
    pump: Box<dyn FnMut() + 'a>,
}

impl Transport for Pumped<'_> {
    type Memory = Mem;

    fn share(&mut self, pixels: usize) -> Result<Mem, Lost> {
        self.end.share(pixels)
    }

    fn call(&mut self, words: Words, memory: Option<&Mem>) -> Result<Words, Lost> {
        self.end
            .calls
            .send((words, memory.map(|m| View(m.0.clone()))))
            .map_err(|_| Lost)?;
        (self.pump)();
        self.end.replies.try_recv().map_err(|_| Lost)
    }

    fn wait(&mut self) -> Result<(), Lost> {
        Ok(())
    }
}

fn link() -> (ChannelPort, ChannelEnd) {
    let (calls_tx, calls_rx) = channel();
    let (replies_tx, replies_rx) = channel();
    let (wake_tx, wake_rx) = channel();
    (
        ChannelPort {
            calls: calls_rx,
            replies: replies_tx,
            wake: wake_tx,
        },
        ChannelEnd {
            calls: calls_tx,
            replies: replies_rx,
            wake: wake_rx,
        },
    )
}

/// Lance l'application 0 : une fenêtre pour qui tient l'autre bout du
/// port.
struct Remotes(Option<ChannelPort>);

impl Shell for Remotes {
    fn launch(&mut self, app: usize) -> Option<Launched> {
        let port = (app == 0).then(|| self.0.take()).flatten()?;
        Some(Launched {
            app: String::from("Ailleurs"),
            title: String::new(),
            icon: None,
            size: Size::new(300, 200),
            min: Size::new(120, 80),
            client: Box::new(RemoteClient::new(port)),
        })
    }
}

fn session(env: &Env, port: ChannelPort) -> Session<'_, 'static> {
    Session::new(
        env.fonts(),
        env.atlas.clone(),
        Setup {
            screen: SCREEN,
            look: look(Theme::Light, Dir::Ltr),
            layout: Layout::Us,
            autostart: &[0],
        },
        Box::new(stones()),
        Box::new(Remotes(Some(port))),
        &DesktopTexts::FR,
    )
    .unwrap()
}

const BACK: u32 = 0xFF20_4060;
const SQUARE: u32 = 0xFF33_CC99;

/// Application d'essai : un fond à la configuration, un carré de dix
/// unités au premier caractère saisi ; note ce qu'elle reçoit.
struct Paint(Arc<Mutex<Vec<Event>>>);

impl App for Paint {
    fn event(&mut self, event: Event, buffer: &mut Surface) -> Rect {
        self.0.lock().unwrap().push(event);
        match event {
            Event::Configure(c) => {
                let all = Rect::from_origin_size(Point::ORIGIN, c.size);
                buffer.canvas().fill_rect(all, Color::from_argb(BACK));
                all
            }
            Event::Input(Input::Text(_)) => {
                let square = Rect::from_ltrb(5, 5, 15, 15);
                buffer.canvas().fill_rect(square, Color::from_argb(SQUARE));
                square
            }
            _ => Rect::EMPTY,
        }
    }
}

/// Couleurs montrées à l'écran au coin de la zone cliente de la fenêtre
/// qui a le clavier : dans le carré, et hors de lui.
fn shown(s: &mut Session<'_, '_>) -> (Option<u32>, Option<u32>) {
    let Some(client) = s
        .desktop()
        .seat()
        .stack()
        .focused()
        .and_then(|w| s.desktop().seat().stack().client_rect(w))
    else {
        return (None, None);
    };
    let mut whole = screen(SCREEN);
    s.desktop_mut().damage_all();
    s.render(&mut whole).unwrap();
    (
        whole.pixel(client.x0() + 8, client.y0() + 8),
        whole.pixel(client.x0() + 40, client.y0() + 40),
    )
}

fn tap(s: &mut Session<'_, '_>, usage: u8) {
    for pressed in [true, false] {
        s.feed(DeviceEvent::Key { usage, pressed }).unwrap();
    }
}

fn press_close(s: &mut Session<'_, '_>) {
    let w = s.desktop().seat().stack().focused().unwrap();
    let close = s
        .desktop()
        .seat()
        .stack()
        .button_rect(w, FrameButton::Close)
        .unwrap();
    let at = s.pointer();
    s.feed(DeviceEvent::Motion {
        dx: close.x0() + 4 - at.x,
        dy: close.y0() + 4 - at.y,
    })
    .unwrap();
    for pressed in [true, false] {
        s.feed(DeviceEvent::Button {
            button: Button::Primary,
            pressed,
        })
        .unwrap();
    }
}

/// Dans le même fil : l'application salue, attache sa surface et dessine,
/// et la fenêtre du bureau montre ce qu'elle a dessiné ; une touche
/// frappée lui arrive, elle redessine ; le bouton Fermer lui est
/// transmis, et la fenêtre ne part que lorsqu'elle s'en va.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, les tests de jaspe-wire parcourent le protocole et a_small_desktop_composes_every_layer la composition"
)]
fn a_remote_application_draws_in_a_window_of_the_desktop() {
    let env = Env::new();
    let (port, end) = link();
    let s = Rc::new(RefCell::new(session(&env, port)));
    assert_eq!(s.borrow().windows(), 1);
    // Avant que l'application ne dessine, la fenêtre montre son fond.
    let (before, _) = shown(&mut s.borrow_mut());
    assert!(before.is_some() && before != Some(BACK));

    let pumped = Rc::clone(&s);
    let end = Pumped {
        end,
        pump: Box::new(move || pumped.borrow_mut().poll().unwrap()),
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut remote = Remote::connect(end, Paint(Arc::clone(&seen))).unwrap();
    assert_eq!(remote.config().size, Size::new(300, 200));
    assert_eq!(shown(&mut s.borrow_mut()), (Some(BACK), Some(BACK)));

    // « a » : le bureau le met en file, l'application le prend à son pas.
    tap(&mut s.borrow_mut(), 0x04);
    assert_eq!(shown(&mut s.borrow_mut()).0, Some(BACK), "pas encore pris");
    while remote.step().unwrap() == Step::Handled {}
    assert_eq!(shown(&mut s.borrow_mut()), (Some(SQUARE), Some(BACK)));
    assert!(
        seen.lock()
            .unwrap()
            .contains(&Event::Input(Input::Text('a')))
    );

    // Fermer : transmis, la fenêtre reste ; l'application s'en va, la
    // fenêtre part au tour suivant.
    press_close(&mut s.borrow_mut());
    assert_eq!(s.borrow().windows(), 1, "à l'application de répondre");
    let mut last = Step::Handled;
    while last == Step::Handled {
        last = remote.step().unwrap();
    }
    assert_eq!(last, Step::Closed);
    assert!(seen.lock().unwrap().contains(&Event::CloseRequested));
    s.borrow_mut().poll().unwrap();
    assert_eq!(s.borrow().windows(), 0);
}

/// Une application qui ne répond pas ne retient pas sa fenêtre : la
/// seconde demande de fermeture la ferme.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720 ; sur l'hôte ; sous Miri, les tests de jaspe-wire parcourent le protocole"
)]
fn a_silent_application_does_not_keep_its_window() {
    let env = Env::new();
    let (port, _end) = link();
    let mut s = session(&env, port);
    press_close(&mut s);
    assert_eq!(s.windows(), 1, "une demande : on attend");
    press_close(&mut s);
    assert_eq!(s.windows(), 0, "deux : la fenêtre part");
}

/// Dans un autre fil, comme un autre processus : l'application tourne
/// seule (`Remote::run`), le bureau la sert à chacun de ses tours.
#[test]
#[cfg_attr(
    miri,
    ignore = "rend des écrans de 1280 × 720, deux fils et des attentes ; sur l'hôte ; sous Miri, les tests de jaspe-wire parcourent le protocole"
)]
fn a_remote_application_runs_in_another_thread() {
    let env = Env::new();
    let (port, end) = link();
    let mut s = session(&env, port);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let theirs = Arc::clone(&seen);
    let app = std::thread::spawn(move || Remote::connect(end, Paint(theirs)).and_then(Remote::run));
    // Le bureau tourne jusqu'à voir ce qu'il attend, vingt secondes au
    // plus.
    let until =
        |s: &mut Session<'_, '_>, what: &str, done: &dyn Fn(&mut Session<'_, '_>) -> bool| {
            for _ in 0..20_000 {
                s.poll().unwrap();
                if done(s) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            panic!("jamais vu : {what}");
        };
    until(&mut s, "le fond de l'application", &|s| {
        shown(s).1 == Some(BACK)
    });
    assert_eq!(shown(&mut s).0, Some(BACK));
    tap(&mut s, 0x04);
    until(&mut s, "le carré", &|s| shown(s).0 == Some(SQUARE));
    press_close(&mut s);
    until(&mut s, "la fenêtre fermée", &|s| s.windows() == 0);
    assert_eq!(app.join().unwrap(), Ok(()));
    let seen = seen.lock().unwrap();
    assert!(seen.contains(&Event::Input(Input::Text('a'))));
    assert_eq!(seen.last(), Some(&Event::CloseRequested));
}
