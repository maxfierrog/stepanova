//! # Stepanova UI
//!
//! What the interface is made of: type, icons, shapes and scenes, and the
//! interactive bubbles laid out of them; and the pages a document has when it
//! brings none. The device shows it, and the server draws the same, for the
//! agent, which so sees what the person will, and for files of it.

pub mod case;
pub mod chain;
pub mod column;
pub mod flow;
pub mod folder;
pub mod geom;
pub mod icon;
pub mod ink;
pub mod keyboard;
pub mod layout;
pub mod leaf;
pub mod list;
pub mod paint;
pub mod pixels;
pub mod print;
pub mod scene;
pub mod snap;
pub mod snippet;
pub mod text;
pub mod token;
pub mod viewport;
pub mod widget;
pub mod book {
    //! The pages of an EPUB: its text, set for a screen.

    mod breaks;
    mod compose;
    pub mod edition;
    #[cfg(any(test, feature = "pack"))]
    pub mod pack;
    pub mod setting;
    pub mod sheets;
    pub mod tome;
}
pub mod bubble {
    //! Interactive bubbles, laid out and drawn.

    pub mod applet;
    pub mod branch;
    pub mod card;
    pub mod division;
    pub mod exhibit;
    pub mod fold;
    pub mod laid;
    pub mod map;
    pub mod object;
    pub mod shown;
    pub mod things;
}
