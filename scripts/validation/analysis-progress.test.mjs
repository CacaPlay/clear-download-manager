import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { acceptFirstUsableAnalysis, currentEarlyChoice, selectEarlyChoice, resetEarlyChoice } from '../../app-ui/modules/media/analysis-progress.js';
const makeState=()=>({busy:true, closeRequested:false, analysis:null, analysisPreview:null, error:'', activeAnalysisRequestId:3, sizeGeneration:5, preparationGeneration:41, videoQuality:'1080', videoFrameRate:60, selectedFormat:'existing-choice', outputMode:'video_webm'});
const packet={requestId:3,generation:5,preparationGeneration:41,preview:{title:'Synthetic',creator:'Fixture',durationLabel:'0:12',availableVideoHeights:[360,720,720,0,-2,99999],audioAvailable:true,formats:[{id:'never'}],sourceUrl:'private',profile:'never'}};
test('first validated preview is informative only; preference and final selection preserved',()=>{
 const s=makeState();
 assert.equal(acceptFirstUsableAnalysis(s,packet),true);
 assert.deepEqual(s.analysisPreview.availableVideoHeights,[720,360]);
 assert.equal(s.analysis,null);
 assert.equal(s.busy,true);
 assert.equal(s.videoQuality,'1080');
 assert.equal(s.videoFrameRate,60);
 assert.equal(s.selectedFormat,'existing-choice');
 assert.equal(s.outputMode,'video_webm');
 assert.equal('formats' in s.analysisPreview,false);
 assert.equal('sourceUrl' in s.analysisPreview,false);
 assert.equal('profile' in s.analysisPreview,false);
 assert.equal(acceptFirstUsableAnalysis(s,{...packet,preview:{...packet.preview,title:'late replacement'}}),false);
 assert.equal(s.analysisPreview.title,'Synthetic');
});
test('late, stale, cancelled, final, error and mismatched progress cannot populate UI',()=>{
 for (const [patch,payload] of [
  [{}, {...packet,requestId:2}], [{}, {...packet,generation:4}],
  [{closeRequested:true},packet], [{busy:false},packet], [{analysis:{title:'final'}},packet],
  [{error:'runtime corrupted'},packet], [{}, {...packet,preview:{title:'bad',availableVideoHeights:[0]}}]
 ]) {
  const s={...makeState(),...patch};
  assert.equal(acceptFirstUsableAnalysis(s,payload),false);
  assert.equal(s.analysisPreview,null);
 }
});
test('subwindow uses separate provisional view and still blocks unproven confirmation while busy',()=>{
 const source=readFileSync(new URL('../../app-ui/subwindow.js',import.meta.url),'utf8');
 assert.match(source,/state\.busy\s*&&\s*state\.analysisPreview\s*&&\s*!state\.analysis/);
 assert.match(source,/const confirmBlocked = [^;]+!earlyChoice && \(state\.busy/);
 assert.match(source,/async function confirmDownload\(\)[\s\S]*?!earlyChoice && \(state\.busy/);
 assert.match(source,/state\.analysisPreview = null;\s*state\.analysis = media;/);
 assert.match(source,/listen\('media-analysis-first-usable'/);
});

test('only current verified token choices can be explicitly selected; final enrichment keeps selected token',()=>{
 const s=makeState();
 const token='a'.repeat(64), later='b'.repeat(64);
 assert.equal(acceptFirstUsableAnalysis(s,{...packet,exactChoices:[
  {token,outputMode:'video_mp4',height:720,frameRate:30},
  {token:later,outputMode:'video_webm',height:360,frameRate:null},
  {token:'x',outputMode:'video_mp4',height:720,frameRate:30},
  {token:'c'.repeat(64),outputMode:'audio_mp3',height:720,frameRate:null}
 ]}),true);
 assert.equal(s.earlyChoices.length,2);
 assert.equal(currentEarlyChoice(s),null);
 assert.equal(selectEarlyChoice(s,token),true);
 assert.equal(currentEarlyChoice(s).token,token);
 s.busy=false;s.analysis={kind:'video',video_choices:[{height:1080}]};
 assert.equal(currentEarlyChoice(s).token,token);
 assert.equal(s.videoQuality,'1080');
 s.activeAnalysisRequestId++;
 assert.equal(currentEarlyChoice(s),null);
});
test('no early confirmation on private/error/obsolete states or duplicate tokens',()=>{
 const s=makeState();const token='d'.repeat(64);
 acceptFirstUsableAnalysis(s,{...packet,exactChoices:[{token,outputMode:'video_mp4',height:720,frameRate:30}]});
 assert.equal(selectEarlyChoice(s,token),true);
 for(const patch of [{closeRequested:true},{error:'corrupt runtime'},{sessionConsent:true},{cookiesPath:'fixture.txt'},{sizeGeneration:6}]){
  assert.equal(currentEarlyChoice({...s,...patch}),null);
 }
 resetEarlyChoice(s);
 assert.equal(currentEarlyChoice(s),null);
});

test('reused preparation label cannot accept a former page with matching reset counters',()=>{
 const s=makeState();
 const token='a'.repeat(64);
 const stale={...packet,preparationGeneration:40,exactChoices:[{token,outputMode:'video_mp4',height:720,frameRate:30}]};
 assert.equal(acceptFirstUsableAnalysis(s,stale),false);
 assert.equal(s.analysisPreview,null);
 assert.equal(acceptFirstUsableAnalysis(s,{...packet,preparationGeneration:undefined}),false);
 assert.equal(acceptFirstUsableAnalysis(s,{...packet,exactChoices:[{token,outputMode:'video_mp4',height:720,frameRate:30}]}),true);
 assert.equal(selectEarlyChoice(s,token),true);
 assert.equal(currentEarlyChoice({...s,preparationGeneration:42}),null);
});
