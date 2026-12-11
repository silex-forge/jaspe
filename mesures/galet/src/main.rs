//! Binaire UEFI de mesure (docs/design/galet.md) : dessine un menu de
//! démarrage avec le sous-ensemble de Jaspe de la variante choisie, pour
//! que l'éditeur de liens garde exactement le code qu'un chargeur
//! garderait. Jamais lancé ni embarqué : seule sa taille compte.
//!
//! Le harnais a besoin de deux blocs `unsafe` que Jaspe n'a pas : un
//! allocateur global (une arène à pointeur, comme celle que Galet prendra
//! par `AllocatePages`) et le point d'entrée UEFI. Le code de Jaspe qu'il
//! appelle reste sans `unsafe`.
#![no_std]
#![no_main]
#![allow(unused_imports)]

extern crate alloc;

use alloc::vec;
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::hint::black_box;
use core::sync::atomic::{AtomicUsize, Ordering};

use jaspe_geom::{PanRect, Point, Rect};
use jaspe_raster::{Canvas, Color, MaskView};
use jaspe_theme::{Scheme, Theme, app_palette};

/// Arène de 4 Mio (en `.bss` : elle ne pèse rien dans le fichier).
const ARENA: usize = 4 << 20;

struct Arena {
    mem: UnsafeCell<[u8; ARENA]>,
    next: AtomicUsize,
}

// SAFETY: un seul fil sous UEFI ; `next` est atomique.
unsafe impl Sync for Arena {}

// SAFETY: chaque bloc rendu est aligné, dans l'arène, et jamais rendu deux
// fois (pas de libération individuelle).
unsafe impl GlobalAlloc for Arena {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let base = self.mem.get().cast::<u8>() as usize;
        let mut cur = self.next.load(Ordering::Relaxed);
        loop {
            let start = (base + cur).next_multiple_of(layout.align()) - base;
            let end = start + layout.size();
            if end > ARENA {
                return core::ptr::null_mut();
            }
            match self
                .next
                .compare_exchange(cur, end, Ordering::Relaxed, Ordering::Relaxed)
            {
                // SAFETY: `start + size <= ARENA`.
                Ok(_) => return unsafe { self.mem.get().cast::<u8>().add(start) },
                Err(v) => cur = v,
            }
        }
    }
    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
}

#[global_allocator]
static HEAP: Arena = Arena {
    mem: UnsafeCell::new([0; ARENA]),
    next: AtomicUsize::new(0),
};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    loop {}
}

const W: u32 = 480;
const H: u32 = 320;
#[allow(dead_code)]
const LABELS: [&str; 4] = [
    "Silex 0.6.0",
    "Windows Boot Manager",
    "ubuntu",
    "UEFI Shell",
];

#[cfg(feature = "a")]
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/atlas.bin"));

#[cfg(all(feature = "b", not(feature = "sans-police")))]
static FONT: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegibleNext[wght].ttf");
#[cfg(all(feature = "b", feature = "sans-police"))]
static FONT: &[u8] = &[];

/// Texte par l'atlas : glyphe trouvé, décompressé, posé ; avance.
#[cfg(feature = "a")]
fn atlas_text(canvas: &mut Canvas<'_>, s: &str, mut x: i32, y: i32, weight: u8, color: Color) {
    let mut buf = vec![0u8; 64 * 64];
    for c in s.chars() {
        let mut at = 0usize;
        while at + 11 <= ATLAS.len() {
            let ch = u32::from_le_bytes([ATLAS[at], ATLAS[at + 1], ATLAS[at + 2], ATLAS[at + 3]]);
            let (wt, left, top) = (ATLAS[at + 4], ATLAS[at + 5] as i8, ATLAS[at + 6] as i8);
            let (w, h, adv) = (ATLAS[at + 7], ATLAS[at + 8], ATLAS[at + 9]);
            let len = usize::from(u16::from_le_bytes([ATLAS[at + 10], ATLAS[at + 11]]));
            let data = ATLAS.get(at + 12..at + 12 + len).unwrap_or_default();
            at += 12 + len;
            if ch != c as u32 || wt != weight {
                continue;
            }
            let n = usize::from(w) * usize::from(h);
            let (mut i, mut o) = (0, 0);
            while i < data.len() && o < n.min(buf.len()) {
                let k = usize::from(data[i]);
                if k < 128 {
                    for &b in data.get(i + 1..i + 2 + k).unwrap_or_default() {
                        if let Some(d) = buf.get_mut(o) {
                            *d = b;
                        }
                        o += 1;
                    }
                    i += 2 + k;
                } else {
                    let v = data.get(i + 1).copied().unwrap_or(0);
                    for _ in 0..k - 126 {
                        if let Some(d) = buf.get_mut(o) {
                            *d = v;
                        }
                        o += 1;
                    }
                    i += 2;
                }
            }
            if let Ok(m) = MaskView::new(
                &buf[..n.min(buf.len())],
                u32::from(w),
                u32::from(h),
                usize::from(w),
            ) {
                canvas.blend_mask(
                    &m,
                    Point::new(x + i32::from(left), y + i32::from(top)),
                    color,
                );
            }
            x += i32::from(adv);
            break;
        }
    }
}

/// Panneau du menu : fond, strate, surface à pans, contour, ligne choisie.
fn panel(canvas: &mut Canvas<'_>, sel: usize) -> (Color, Color) {
    let p = app_palette(Scheme::Etincelle, Theme::Dark);
    let c = |t: jaspe_theme::Rgb| Color::from_argb(t.argb());
    canvas.fill_rect(Rect::from_ltrb(0, 0, W as i32, H as i32), c(p.bureau));
    let r = Rect::from_ltrb(40, 30, 440, 290);
    canvas.fill_strate(&PanRect::new(r, 4), 2, c(p.strate));
    canvas.fill_pan(&PanRect::new(r, 4), c(p.eleve));
    canvas.stroke_pan(&PanRect::new(r, 4), 1, c(p.bordure));
    let row = Rect::from_ltrb(41, 80 + 32 * sel as i32, 439, 112 + 32 * sel as i32);
    canvas.fill_rect(row, c(p.selection));
    canvas.fill_rect(Rect::from_ltrb(41, row.y0(), 44, row.y1()), c(p.encre));
    (c(p.texte), c(p.texte_doux))
}

#[cfg(not(any(feature = "c", feature = "boot")))]
fn draw(px: &mut [u32], sel: usize) -> u32 {
    let Ok(mut canvas) = Canvas::new(px, W, H, W as usize) else {
        return 0;
    };
    let (ink, soft) = panel(&mut canvas, sel);
    let _ = (ink, soft);
    #[cfg(all(feature = "a", not(feature = "b")))]
    {
        atlas_text(
            &mut canvas,
            black_box("Choisissez un système"),
            60,
            60,
            1,
            ink,
        );
        for (k, l) in LABELS.iter().enumerate() {
            atlas_text(&mut canvas, black_box(l), 72, 100 + 32 * k as i32, 0, ink);
        }
        atlas_text(
            &mut canvas,
            black_box("Démarrage dans 5 s"),
            60,
            270,
            0,
            soft,
        );
    }
    #[cfg(feature = "b")]
    {
        use jaspe_text::{Font, GlyphCache, Layout, Paragraph, Style};
        let _ = atlas_text;
        let Ok(face) = Font::parse(black_box(FONT)) else {
            return 1;
        };
        let fonts = [face.with_weight(400)];
        let mut cache = GlyphCache::new(1 << 20);
        let mut y = 60;
        for l in [
            &"Choisissez un système",
            &LABELS[0],
            &LABELS[1],
            &LABELS[2],
            &LABELS[3],
        ] {
            let p = Paragraph::new(
                &fonts,
                black_box(l.as_bytes()),
                &Style::new(14),
                &Layout::new(20),
            );
            let _ = p.draw(
                &fonts,
                &mut cache,
                0,
                &mut canvas,
                Point::new(72, y),
                ink,
                soft,
            );
            y += 32;
        }
    }
    px.iter().fold(0u32, |a, &v| a.rotate_left(5) ^ v)
}

#[cfg(feature = "c")]
fn draw(px: &mut [u32], sel: usize) -> u32 {
    use jaspe_geom::{Region, Size};
    use jaspe_icons::{Atlas, IconCache};
    use jaspe_text::{Font, GlyphCache};
    use jaspe_ui::{Axis, Fonts, Kind, Resources, Style, Ui};
    use jaspe_widgets::{Button, ButtonKind, Label, List, ListModel};
    let _ = (panel, atlas_text);
    struct Entries;
    impl ListModel for Entries {
        fn len(&self) -> usize {
            LABELS.len()
        }
        fn text(&self, i: usize, out: &mut alloc::vec::Vec<u8>) {
            out.extend_from_slice(LABELS.get(i).copied().unwrap_or("").as_bytes());
        }
    }
    let Ok(face) = Font::parse(black_box(FONT)) else {
        return 1;
    };
    let regular = [face.with_weight(400)];
    let strong = [face.with_weight(600)];
    let Ok(mut ui) = Ui::new(
        Fonts {
            regular: &regular,
            strong: &strong,
        },
        Style::new(Kind::Stack(Axis::Vertical)),
    ) else {
        return 2;
    };
    if let Ok(a) = Atlas::parse(jaspe_iconpark::ATLAS) {
        ui.set_atlas(a);
    }
    let root = ui.root();
    let _ = Label::add(
        &mut ui,
        root,
        "Choisissez un système",
        jaspe_theme::font::TITRE,
        jaspe_theme::Token::Texte,
    );
    let _ = List::add(&mut ui, root, alloc::boxed::Box::new(Entries), false);
    let _ = Button::add(&mut ui, root, "Démarrer", ButtonKind::Primary, false);
    let mut work = ui.default_work();
    let _ = ui.frame(Size::new(W, H), &mut work);
    let Ok(mut canvas) = Canvas::new(px, W, H, W as usize) else {
        return 3;
    };
    let mut glyphs = GlyphCache::new(1 << 20);
    let mut icons = IconCache::new(1 << 18);
    let mut region = Region::new();
    region.add(Rect::from_ltrb(0, 0, W as i32, H as i32));
    let mut res = Resources {
        palette: app_palette(Scheme::Etincelle, Theme::Dark),
        glyphs: &mut glyphs,
        icons: &mut icons,
    };
    let _ = black_box(sel);
    ui.render(&mut canvas, Point::ORIGIN, &region, &mut res);
    px.iter().fold(0u32, |a, &v| a.rotate_left(5) ^ v)
}

#[cfg(feature = "boot")]
fn draw(px: &mut [u32], sel: usize) -> u32 {
    use jaspe_boot::{BootIcon, BootMenu, GopFormat, Key};
    use jaspe_geom::Size;
    let _ = panel;
    // Icônes de tête (0.38.0) : le jeu pré-rendu entier est embarqué.
    let icons = [Some(BootIcon::Silex), Some(BootIcon::OtherSystem)];
    let Ok(mut menu) = BootMenu::with_icons(
        jaspe_ui::Fonts {
            atlas: &jaspe_atlas::BOOT,
        },
        black_box(&LABELS),
        black_box(&icons),
        sel,
        5,
        Size::new(W, H),
        app_palette(Scheme::Etincelle, Theme::Dark),
    ) else {
        return 1;
    };
    let _ = menu.render(px, W as usize, GopFormat::Rgbx);
    let k = Key::from_uefi(black_box(sel as u16), black_box(0x0D));
    if let Ok(Some(_)) = menu.key(k) {
        return 4;
    }
    let _ = menu.tick();
    let _ = menu.render(px, W as usize, GopFormat::Bgrx);
    px.iter().fold(0u32, |a, &v| a.rotate_left(5) ^ v)
}

/// Point d'entrée UEFI : la table du système sert de graine opaque.
#[unsafe(export_name = "efi_main")]
pub extern "efiapi" fn efi_main(
    _image: *mut core::ffi::c_void,
    st: *mut core::ffi::c_void,
) -> usize {
    let mut px = vec![0u32; (W * H) as usize];
    draw(&mut px, black_box(st as usize) % 4) as usize
}
