import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {installEnv} from './env.mjs';
import {search,cardsPerRow} from '../../ui/js/logic/searchRanking.js';

const env=installEnv();
const {resultsHtml,searchKeys} = await import('../../ui/js/views/search.js');
const load = name => JSON.parse(readFileSync(new URL('./search/'+name+'.json',import.meta.url)));
const data=load('demo-catalog'), expected=load('expected-results');

test('search follows all board results, source-specific hits, accents and widths',()=>{
 for(const {query,source,top,counts,...lists} of expected.cases){
  const r=search(data,query,source);
  assert.equal(r.top && r.top.kind+':'+r.top.id,top);
  assert.deepEqual(r.counts,counts);
  for(const [key,ids] of Object.entries(lists)) assert.deepEqual(r[key].map(x=>x.id+(x.hits===undefined?'':'('+x.hits+')')),ids);
 }
 for(const [width,n] of expected.cardsPerRow) assert.equal(cardsPerRow(width),n);
 assert.equal(cardsPerRow(90),1);
});
test('All removes top from rows, links details and exposes queue actions',()=>{
 const html=resultsHtml('His World',data,6);
 assert.equal(html.split('data-fk="find-song-s2-false"').length,2);
 assert.match(html,/data-act="playTop" data-ctx="search"/);
 assert.match(html,/data-route="artist"/);
 assert.match(html,/data-cols="6"/);
 assert.equal((html.match(/data-song=/g)||[]).length,4);
 assert.doesNotMatch(resultsHtml('crush',data,6),/<h2>Artists/);
});
test('tabs include top, group playlists, disable zeros and fall back to All',()=>{
 const html=resultsHtml('His World',data,8,'all','playlists');
 assert.match(html,/Your playlists[^]*From your services/);
 assert.match(html,/data-route="playlist"/);
 assert.match(resultsHtml('His World',data,8,'all','songs'),/data-song="s2"/);
 const empty=resultsHtml('zzzz',data,8,'spotify','albums');
 assert.match(empty,/Nothing from Spotify/);
 assert.match(empty,/data-tab="all" aria-selected="true" tabindex="0"/);
 assert.equal((empty.match(/disabled/g)||[]).length,4);
 assert.equal(searchKeys({target:{dataset:{}},key:'ArrowRight'}),false);
});

for (const expanded of [false,true]) test('source privacy for '+(expanded?'appleBrowse':'appleSearch'),async t=>{
 const {onBridge}=await import('../../ui/js/host.js');
 const {setRoute}=await import('../../ui/js/router.js');
 const {loadLibrary}=await import('../../ui/js/state.js');
 const {DEMO}=await import('../../ui/js/demo.js');
 const {selectSource,onSearchInput,searchAction}=await import('../../ui/js/views/search.js');
 const {renderView}=await import('../../ui/js/views/index.js');
 t.mock.timers.enable({apis:['setTimeout']});
 loadLibrary(DEMO);
 setRoute({name:'search',q:''});
 onBridge({op:'appleStatus',payload:{state:'connected'}});
 onBridge({op:'appleBrowseState',payload:{generation:expanded?3:2,provider:'appleMusic',enabled:{search:expanded}}});
 const requests=()=>env.take().map(([op])=>op).filter(op=>op==='appleBrowse'||op==='appleSearch');
 const op=expanded?'appleBrowse':'appleSearch';
 env.take();
 onSearchInput('public'+expanded);
 t.mock.timers.tick(250);
 assert.deepEqual(requests(),[op]);
 onSearchInput('pending');
 t.mock.timers.tick(100);
 selectSource('local');
 t.mock.timers.tick(300);
 assert.deepEqual(requests(),[]);
 for (const id of ['local','spotify','soundcloud']) {
  selectSource(id);
  onSearchInput('private '+id);
  renderView({keepFocus:true});
  renderView();
  searchAction('findRetry',{});
  t.mock.timers.tick(300);
  assert.ok(env.calls.some(([name,p])=>name==='search' && p.query==='private '+id));
  assert.deepEqual(requests(),[]);
 }
 selectSource('apple');
 t.mock.timers.tick(250);
 assert.deepEqual(requests(),[op]);
 onSearchInput('');
 selectSource('all');
 onBridge({op:'appleStatus',payload:{state:'signedOut'}});
});

test('expanded Apple search scopes covers and actions to a generation and keeps 25 results',async()=>{
 const {onBridge}=await import('../../ui/js/host.js');
 const {setRoute}=await import('../../ui/js/router.js');
 const {loadLibrary}=await import('../../ui/js/state.js');
 const {DEMO}=await import('../../ui/js/demo.js');
 const {requestCatalog,AB,colOf}=await import('../../ui/js/appleBrowse.js');
 const {browsePayload}=await import('../../ui/js/logic/appleWire.js');
 const {viewSearch,searchAction}=await import('../../ui/js/views/search.js');
 loadLibrary(DEMO);
 const provider='appleMusic',generation=5,view='search',collection={provider,key:'k7',revision:0};
 const ref=(kind,id)=>({provider,kind,id,namespace:'catalog'});
 const card=(kind,n)=>({kind:'card',reference:ref(kind,'d'+n),catalogId:String(n),title:'Example '+kind+n,year:2025,artKey:'d'+n});
 const shelf=(n,items)=>({kind:'shelf',title:'Localized',reference:ref('shelf','s'+n),items});
 const row={kind:'song',occurrenceKey:'w4',position:0,availability:'playable',track:{identity:{catalog:'100'},title:'Example song',artist:'Example artist1',durationMs:90000}};
 const calls=[];
 window.banana.appleBrowse=p=>calls.push(p);
 const emit=(op,payload)=>onBridge({op,payload});
 setRoute({name:'search',q:'Example'});
 emit('appleStatus',{state:'connected'});
 emit('appleBrowseState',{generation,provider,enabled:{search:true,albumTracks:true,playlistTracks:true}});
 assert.equal(browsePayload(view,null,null,false,'\n'),null);
 assert.equal(browsePayload(view,null,null,false,'a'.repeat(257)),null);
 requestCatalog('Old');
 requestCatalog('Example');
 assert.deepEqual(calls.at(-1),{view,query:'Example',refresh:false});
 const page={id:calls.length,provider,generation,collection,view,items:[shelf(1,[row,row]),shelf(2,[card('artist',1)]),shelf(3,Array.from({length:30},(_,i)=>card('album',i+2))),shelf(4,[card('playlist',50)])]};
 emit('appleBrowsePage',{...page,id:page.id-1});
 assert.equal(colOf(view).state,'loading');
 emit('appleBrowsePage',page);
 assert.equal(colOf(view).items[2].items.length,25);
 const art_url='/art/'+'a'.repeat(32)+'.jpg';
 const art={generation,provider,collection,resource_id:'d2',art_key:'d2',art_url};
 emit('appleBrowseArt',{...art,generation:4});
 assert.ok(!viewSearch('Example').includes(art_url));
 emit('appleBrowseArt',art);
 const html=viewSearch('Example');
 assert.ok(html.includes(art_url));
 assert.match(html,/data-route="appleArtist" data-id="1"/);
 assert.match(html,/2025/);
 assert.match(html,/Example playlist50/);
 assert.match(html,/data-tab="songs"[^>]*>Songs<span>1</);
 const ai=[...AB.reg].find(([,x])=>x.ref?.kind==='album')[0];
 searchAction('findOpen',{dataset:{ai}});
 assert.equal(calls.at(-1).view,'albumTracks');
 assert.equal(calls.at(-1).detail.id,'d2');
 emit('appleStatus',{state:'signedOut'});
 assert.equal(colOf(view),null);
});
