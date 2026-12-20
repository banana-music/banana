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

#[test]
fn an_evicted_cover_is_rebound_only_where_it_appears_even_on_a_second_report() {
    let mut rig = art_rig(&[]);
    rig.send(queue_art(1, &[]));
    let mut pages = Vec::new();
    for query in 1..=16 {
        let mut ids = numbered(&format!("p{query}x"), 10);
        if query <= 2 {
            ids[0] = "shared".into();
        }
        rig.search_covers(query, &songs_with_art(&ids, Art::Own), &mut pages);
    }
    let first = page_covers(&pages);
    assert_eq!(first.len(), 160);
    let old = &first[0].2;
    assert_eq!(old.token, first[10].2.token);
    rig.worker.register_songs(&songs_with_art(
        &numbered("c", MAX_COLD_RECORDS + 10),
        Art::Own,
    ));

    let start = rig.worker.art_registry.counters();
    let told = page_covers(&rig.send(want(1, old)));
    let end = rig.worker.art_registry.counters();
    assert_eq!(end.registered - start.registered, 1);
    assert_eq!(end.evicted - start.evicted, 1);
    assert_eq!(told.len(), 2);
    for (binding, previous) in told.iter().zip([&first[0], &first[10]]) {
        assert_eq!((&binding.0, &binding.1), (&previous.0, &previous.1));
        assert_ne!(binding.2.token, old.token);
        assert_eq!(binding.2.token, told[0].2.token);
    }
    let miss = WorkerMsg::Requests(vec![AppleRequest::ArtMiss(AppleArtMiss {
        generation: 1,
        token: old.token.clone(),
        revision: old.revision,
        art_url: format!("/art/{}.jpg", "0".repeat(32)),
    })]);
    assert_eq!(page_covers(&rig.send(miss)), told);
    assert_eq!(
        rig.worker.art_registry.counters().registered,
        end.registered
    );
}

#[test]
fn a_batch_recovers_browse_and_search_slots_but_skips_an_outdated_revision() {
    let mut rig = new_rig(&[]);
    quick_browse(&mut rig);
    sign_in_browse(&mut rig);
    rig.send(queue_art(1, &[]));
    rig.link.0.lock().unwrap().browse_art = Art::Own;
    let albums = rig.browse(400, req(AppleBrowseView::LibraryAlbums));
    let browse = page_covers(&albums);
    assert_eq!(browse.len(), 2);
    let mut pages = Vec::new();
    rig.search_covers(7, &songs_with_art(&numbered("s", 2), Art::Own), &mut pages);
    let search = page_covers(&pages);
    rig.worker.register_songs(&songs_with_art(
        &numbered("c", MAX_COLD_RECORDS + 10),
        Art::Own,
    ));
    let mut live = Vec::new();
    rig.search_covers(
        8,
        &songs_with_art(&numbered("live", 1), Art::Own),
        &mut live,
    );
    let mut older = page_covers(&live).remove(0).2;
    older.revision += 1;
    assert!(page_covers(&rig.send(want(1, &older))).is_empty());

    let requested = [&browse[1], &search[0]];
    let out = rig.send(WorkerMsg::Requests(vec![AppleRequest::ArtDemand(
        AppleArtDemand {
            generation: 1,
            subscription: 1,
            sequence: 2,
            add: [&browse[1].2, &search[0].2, &older]
                .into_iter()
                .map(|art| ArtWant {
                    token: art.token.clone(),
                    revision: art.revision,
                    visibility: ArtVisibility::Visible,
                })
                .collect(),
            remove: Vec::new(),
        },
    )]));
    let told = page_covers(&out);
    assert_eq!(told.len(), requested.len());
    for (binding, previous) in told.iter().zip(requested) {
        assert_eq!((&binding.0, &binding.1), (&previous.0, &previous.1));
        assert_ne!(binding.2.token, previous.2.token);
    }
}

#[test]
fn a_token_older_than_the_eviction_history_still_recovers_and_a_new_account_gets_every_slot() {
    let mut rig = art_rig(&[]);
    rig.send(queue_art(1, &[]));
    let mut pages = Vec::new();
    rig.search_covers(1, &songs_with_art(&numbered("s", 3), Art::Own), &mut pages);
    let old = page_covers(&pages).remove(0).2;
    rig.worker.register_songs(&songs_with_art(
        &numbered("c", MAX_COLD_RECORDS + MAX_LIVE_DEMAND),
        Art::Own,
    ));
    let restored = page_covers(&rig.send(want(1, &old)));
    assert_eq!(restored.len(), 3);
    assert_ne!(restored[0].2.token, old.token);
    assert_eq!(page_covers(&rig.send(queue_art(2, &[]))).len(), 3);
    assert!(page_covers(&rig.send(want(2, &old))).is_empty());
}
