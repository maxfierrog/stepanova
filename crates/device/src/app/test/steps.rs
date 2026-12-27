//! Trials of going from one library to another under one screen.

use super::*;

use crate::store::libraries::Libraries;
use crate::tour::Tour;

/// The two libraries in `home`, the other of a server not paired with.
fn pair(home: &TempDir) -> (Libraries, DeviceID) {
    let (libraries, other) = two(home.path());
    let bond = home
        .path()
        .join(format!("libraries/{other}/bond"));
    fs::write(bond, "https://other.example:7830\n\n\n").unwrap();
    (libraries, other)
}

/// Where taps go that step into the second of two libraries, once Settings
/// shows.
fn way() -> [Point; 3] {
    let home = tempdir().unwrap();
    let (libraries, _) = pair(&home);
    let first = libraries
        .store(None)
        .unwrap()
        .device();
    let (_dir, app) = stored();
    let ports = app
        .ports
        .reporting(channel().0, first)
        .within(Arc::new(libraries));
    let mut app = App { ports, ..app };
    act(&mut app, swiped(Side::Left));
    let group = tap(&mut app, sidebar::Id::Group(Group::Library));
    let library = tap(&mut app, libraries::Id::Library(1));
    let open = find(&app, server::Id::Open).unwrap();
    [group, library, open]
}

#[test]
fn another_library_is_stepped_into_while_the_screen_goes_on() {
    let home = tempdir().unwrap();
    let (libraries, other) = pair(&home);
    let store = libraries.store(None).unwrap();
    let (screen, shown) = channel();
    let (tell, heard) = channel();
    let tour = Tour::new(Arc::new(libraries), screen, (1620, 2160), heard);
    let gone = thread::spawn(move || tour.run(store).unwrap());
    let told = |report: Report| tell.send(report).unwrap();
    let first = || {
        shown
            .iter()
            .take_while(|input| !matches!(input, Input::Cmd(Cmd::Tell)))
            .collect::<Vec<Input>>()
    };
    first();
    told(swiped(Side::Left));
    way().into_iter().for_each(|at| {
        told(Event::Tap(at).into());
    });
    told(Event::Turn(Facing::Right).into());
    let then = first();
    let has = |is: fn(&Cmd) -> bool| {
        then.iter()
            .any(|input| matches!(input, Input::Cmd(cmd) if is(cmd)))
    };
    assert!(
        !has(|cmd| matches!(cmd, Cmd::Quit)),
        "the screen stays"
    );
    assert!(
        !has(|cmd| matches!(cmd, Cmd::Clean)),
        "nor does it flash"
    );
    let turned = then
        .iter()
        .rev()
        .find_map(|input| match input {
            Input::Cmd(Cmd::Turn(turn)) => Some(*turn),
            _ => None,
        });
    assert_eq!(turned, Some(Facing::Right), "held as it was");
    told(News::Shown.into());
    told(Report::Quit);
    assert_eq!(gone.join().unwrap(), (After::Return, 0));
    let inside = fs::read_to_string(home.path().join("inside")).unwrap();
    assert_eq!(inside, other.to_string());
}
