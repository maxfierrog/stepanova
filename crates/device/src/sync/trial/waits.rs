//! What a person waits for while a pass is on, or what they did just before
//! one: it is done then, not once the next one is due.

use std::mem;

use super::*;

/// Has `act` done, by the app, before exchange `at` with the server.
fn during(far: &Far, at: usize, act: impl FnOnce() + Send + 'static) {
    let (mut act, mut exchanges) = (Some(act), 0);
    far.cut(move || {
        exchanges += 1;
        if let Some(act) = act.take_if(|_| exchanges > at) {
            act();
        }
        None
    });
}

/// A sync thread's lines for `tablet`, the app's orders to it, and what it
/// tells the app.
fn ordered(tablet: &Tablet) -> (Mirror, Sender<Command>, Receiver<Report>) {
    let device = tablet.mirror.device;
    let (mut mirror, heard) = hearing(&tablet.address, &tablet.tasks, device);
    let (orders, inbox) = channel();
    mirror.inbox = Some(inbox);
    (mirror, orders, heard)
}

/// Has `mirror` do a pass, `act` told the number of each exchange with the
/// server before it: before which of them the app `heard` that `doc` came
/// back, and how many there were.
fn reached(
    far: &Far,
    doc: DocID,
    (mirror, heard): (&Mirror, Receiver<Report>),
    mut act: impl FnMut(usize) + Send + 'static,
) -> (usize, usize) {
    let counts: Arc<Mutex<(usize, usize)>> = Arc::default();
    let counted = Arc::clone(&counts);
    far.cut(move || {
        let (there, all) = &mut *counted.lock().unwrap();
        act(*all);
        if landed(&heard, doc) {
            *there = *all;
        }
        *all += 1;
        None
    });
    mirror
        .fresh(Command::Sync)
        .unwrap();
    far.cut(|| None);
    *counts.lock().unwrap()
}

/// Whether `doc` is said to have come back in what the app `heard`.
fn landed(heard: &Receiver<Report>, doc: DocID) -> bool {
    heard.try_iter().any(|told| {
        matches!(told, Report::News(News::Landed(at, Ok(()))) if at == doc)
    })
}

#[test]
fn what_is_unloaded_during_a_pull_is_let_go_of_by_its_end() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    (0..6u8).for_each(|n| {
        one.note(&format!("Note {n}"), &[n; 40]);
    });
    assert!(one.synced());
    let (mirror, orders, _heard) = ordered(two);
    let file = two.shows(pair.doc).unwrap();
    let (tasks, doc) = (two.tasks.clone(), pair.doc);
    during(&pair.far, 9, move || {
        unloaded(&tasks, doc);
        orders.send(Command::Look).unwrap();
    });
    mirror
        .fresh(Command::Sync)
        .unwrap();
    two.swept();
    assert!(!object(&two.root, file).exists());
}

#[test]
fn a_document_opened_while_much_is_sent_comes_before_the_rest_goes() {
    let pair = Pair::new();
    let two = &pair.tablets[1];
    two.unload(pair.doc);
    assert!(two.synced());
    (0..12u8).for_each(|n| {
        two.note(&format!("Note {n}"), &[n; 40]);
    });
    let (mirror, orders, heard) = ordered(two);
    let (tasks, doc) = (two.tasks.clone(), pair.doc);
    let lines = (&mirror, heard);
    let (there, all) = reached(&pair.far, doc, lines, move |now| {
        if now == 5 {
            tasks
                .send(Task::Want { doc, wanted: true })
                .unwrap();
            orders.send(Command::Look).unwrap();
        }
    });
    assert!(
        (6..all / 2).contains(&there),
        "there by {there} of {all}"
    );
}

#[test]
fn a_document_comes_back_as_it_was_last_written_anywhere() {
    [Command::Look, Command::Sync]
        .into_iter()
        .for_each(|command| {
            let pair = Pair::new();
            let [one, two] = &pair.tablets;
            two.unload(pair.doc);
            assert!(two.synced());
            let latest = one.write(pair.doc, b"written elsewhere since");
            assert!(one.synced());
            two.want(pair.doc);
            let (mirror, _orders, heard) = ordered(two);
            let (tasks, doc) = (two.tasks.clone(), pair.doc);
            let first = Arc::new(Mutex::new(None));
            let seen = Arc::clone(&first);
            pair.far.cut(move || {
                if landed(&heard, doc) {
                    let shown = load(&tasks, doc).doc.tree();
                    *seen.lock().unwrap() = media(&shown.body);
                }
                None
            });
            mirror.fresh(command).unwrap();
            pair.far.cut(|| None);
            let first = first.lock().unwrap().take();
            let first = first.or_else(|| two.shows(pair.doc));
            assert_eq!(first, Some(latest), "{command:?}");
        });
}

#[test]
fn settings_changed_just_before_are_sent_too() {
    let pair = Pair::new();
    let one = &pair.tablets[0];
    one.set(7);
    assert!(one.synced());
    let mut profile = Profile::default();
    profile.settings.idle = 8;
    one.tasks
        .send(Task::Profile(profile))
        .unwrap();
    assert!(one.synced());
    assert_eq!(pair.far.idle(one), Some(8));
}

#[test]
fn a_journal_left_as_the_power_went_after_unloading_holds_nothing_up() {
    let Pair {
        tablets,
        _dir,
        doc,
        far: _far,
    } = Pair::new();
    let [one, _two] = tablets;
    one.unload(doc);
    assert!(one.synced());
    let one = one.stopped(|root| {
        let dir = folder(root, doc).join("journal");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("0000000000000001"), b"a record").unwrap();
    });
    assert!(one.synced());
    assert_eq!(one.owes(), []);
}

#[test]
fn what_came_back_is_sent_to_a_server_put_back_to_before_it() {
    let pair = Pair::new();
    let [one, two] = &pair.tablets;
    two.unload(pair.doc);
    assert!(two.synced());
    pair.far.stopped(saved);
    one.write(pair.doc, b"written elsewhere since");
    assert!(one.synced());
    two.regain(pair.doc);
    pair.far.stopped(returned);
    assert!(two.synced());
    same(two, &pair.far);
}

#[test]
fn a_document_wanted_before_a_pass_comes_before_all_it_sends() {
    let pair = Pair::new();
    let two = &pair.tablets[1];
    two.unload(pair.doc);
    assert!(two.synced());
    (0..12u8).for_each(|n| {
        two.note(&format!("Note {n}"), &[n; 40]);
    });
    two.want(pair.doc);
    let (mirror, _orders, heard) = ordered(two);
    let lines = (&mirror, heard);
    let (there, all) = reached(&pair.far, pair.doc, lines, |_| ());
    assert!(
        (1..all / 4).contains(&there),
        "there by {there} of {all}"
    );
}

#[test]
fn what_is_deleted_during_a_pull_comes_back_if_written_elsewhere() {
    (1..20).step_by(2).for_each(|at| {
        let pair = Pair::new();
        let [one, two] = &pair.tablets;
        (0..6u8).for_each(|n| {
            one.note(&format!("Note {n}"), &[n; 40]);
        });
        one.write(pair.doc, b"written elsewhere since");
        assert!(one.synced());
        let (mirror, orders, _heard) = ordered(two);
        let (tasks, doc) = (two.tasks.clone(), pair.doc);
        during(&pair.far, at, move || {
            tasks
                .send(Task::Delete { doc })
                .unwrap();
            orders.send(Command::Sync).unwrap();
        });
        mirror
            .fresh(Command::Sync)
            .unwrap();
        pair.far.cut(|| None);
        assert!(two.synced());
        assert_eq!(
            two.docs().contains_key(&pair.doc),
            pair.far.head(pair.doc).is_some(),
            "deleted at exchange {at}"
        );
    });
}

/// Has a tablet with four notes of four versions each start again, one of
/// them linked to a note that is gone, if `gone`, or wanted back, if not, and
/// has it do a pass: the most versions its store read in one task.
fn read_at_once(gone: bool) -> usize {
    let (dir, home) = (tempdir().unwrap(), tempdir().unwrap());
    let far = Far::new(home.path());
    let one = Tablet::new(dir.path(), &far.address);
    let notes = [1, 2, 3, 4u8].map(|n| {
        let doc = one.note(&format!("Note {n}"), &[n; 9]);
        (1..=4u8).for_each(|version| {
            one.write(doc, &[10 * n + version; 9]);
            one.mint(doc, "Linked");
        });
        doc
    });
    let source = one.note("Source", b"source");
    assert!(one.synced());
    one.link(notes[0], (source, far.head(source).unwrap()));
    match gone {
        false => one.unload(notes[1]),
        true => one.delete(source),
    }
    assert!(one.synced());
    let mut one = one.stopped(|_| ());
    if !gone {
        one.want(notes[1]);
    }
    let (tasks, inbox) = channel();
    let store = mem::replace(&mut one.mirror.store, tasks);
    let counting = thread::spawn(move || {
        let read = || made(&store, |store| Ok(store.learned())).unwrap();
        let mut before = read();
        inbox
            .iter()
            .map(|task| {
                store.send(task).unwrap();
                let now = read();
                now - mem::replace(&mut before, now)
            })
            .max()
    });
    assert!(one.synced());
    let (tasks, _) = channel();
    one.mirror.store = tasks;
    counting.join().unwrap().unwrap()
}

#[test]
fn no_task_of_the_first_pass_reads_more_than_one_note() {
    let most = [true, false].map(read_at_once);
    assert!(most.iter().all(|read| *read <= 4), "{most:?}");
}
