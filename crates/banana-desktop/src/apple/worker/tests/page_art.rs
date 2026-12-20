use super::*;

#[test]
fn the_items_of_a_page_get_the_tokens_of_their_covers_also_when_the_host_names_its_account_later() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    let generation = sign_in_browse(&mut rig);
    rig.link.0.lock().unwrap().browse_art = Art::Own;
    let mut out = rig.browse(400, req(AppleBrowseView::LibraryAlbums));
    out.extend(art_idle(&mut rig));
    assert!(
        page_covers(&out).is_empty(),
        "no account number yet, so nothing to name covers under"
    );
    let page = page_for(&out, 400).expect("albums page");
    let items: Vec<ArtSlot> = page
        .4
        .iter()
        .filter_map(|item| {
            Some(ArtSlot::Item {
                key: item_art_key(item)?,
                id: item_resource_id(item)?,
            })
        })
        .collect();
    assert_eq!(items.len(), 2);
    let told = page_covers(&rig.send(queue_art(1, &[])));
    assert_eq!(
        told.iter()
            .map(|(_, slot, _)| slot.clone())
            .collect::<Vec<_>>(),
        items
    );
    assert!(told.iter().all(|(page, ..)| matches!(
        page,
        ArtPage::Browse { generation: told, .. } if *told == generation
    )));
    assert_ne!(told[0].2.token, told[1].2.token);
    // The same page asked for again names the same tokens.
    let again = page_covers(&rig.browse(401, req(AppleBrowseView::LibraryAlbums)));
    assert_eq!(
        again
            .iter()
            .map(|(.., art)| art.token.clone())
            .collect::<Vec<_>>(),
        told.iter()
            .map(|(.., art)| art.token.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_page_item_whose_record_was_pushed_out_is_named_again_when_it_is_asked_for() {
    let mut rig = art_rig(&[]);
    rig.send(queue_art(1, &[]));
    answer_search(&rig, &["101"], Art::Own);
    rig.send(search(7));
    let mut out = rig.until(|seen| !page_covers(seen).is_empty());
    out.extend(art_idle(&mut rig));
    let (page, slot, old) = page_covers(&out).remove(0);
    assert_eq!(page, ArtPage::Search { query: 7 });
    rig.worker.register_songs(&songs_with_art(
        &numbered("c", MAX_COLD_RECORDS + 10),
        Art::Own,
    ));
    let told = page_covers(&rig.send(want(1, &old)));
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!((&told[0].0, &told[0].1), (&page, &slot));
    assert_ne!(told[0].2.token, old.token);
    // A page that reports the old one lost is told the new one just the same.
    let miss = WorkerMsg::Requests(vec![AppleRequest::ArtMiss(AppleArtMiss {
        generation: 1,
        token: old.token.clone(),
        revision: old.revision,
        art_url: format!("/art/{}.jpg", "0".repeat(32)),
    })]);
    let again = page_covers(&rig.send(miss));
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].2.token, told[0].2.token);
    // Asked for by its new token it is shown.
    let mut out = rig.send(want(2, &told[0].2));
    out.extend(art_idle(&mut rig));
    assert!(
        events(&out).iter().any(|event| matches!(event,
            AppleEvent::ArtState { records, .. }
                if records.iter().any(|art| art.token == told[0].2.token && ready(art)))),
        "{out:?}"
    );
}
