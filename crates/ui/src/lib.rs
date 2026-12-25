//! # Stepanova UI
//!
//! What the interface is made of: type, icons, shapes and scenes, and the
//! interactive bubbles laid out of them. The device shows it, and the server
//! draws the same for the agent, which so sees a bubble as the person will.

pub mod case;
pub mod column;
pub mod flow;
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
pub mod bubble {
    //! Interactive bubbles, laid out and drawn.

    pub mod applet;
    pub mod card;
    pub mod exhibit;
    pub mod laid;
    pub mod map;
    pub mod object;
}
