"use strict";
const assert=require("node:assert/strict"), fs=require("node:fs"), path=require("node:path"), vm=require("node:vm");
const html=fs.readFileSync(path.join(__dirname,"..","src","report.html"),"utf8");
const mark="/*__FILEDNA_DATA__*/null";
assert.equal(html.split(mark).length,2,"Exactly one embedding marker");
assert.match(html,/default-src 'none'/);assert.match(html,/connect-src 'none'/);assert.match(html,/prefers-reduced-motion:reduce/);
assert.match(html,/@NeyzerFromNether/);
assert.doesNotMatch(html,/\b(?:innerHTML|outerHTML|insertAdjacentHTML|eval|fetch|XMLHttpRequest)\s*[=(]/);
const script=html.match(/<script>([\s\S]*?)<\/script>/)[1];
class MockNode{
 constructor(tag){this.tagName=tag;this.children=[];this.style={};this.dataset={};this.attrs={};this._text="";this.listeners={};this.value="";this.hidden=false;this.disabled=false;this.className="";this.tabIndex=0;
 this.classList={toggle:(name,on)=>{let r=this.className.split(/\s+/).filter(Boolean).filter(k=>k!==name);if(on)r.push(name);this.className=r.join(" ");}};}
 get textContent(){return this._text+this.children.map(n=>n.textContent).join("");}
 set textContent(s){this._text=String(s);this.children=[];}
 append(...nodes){this.children.push(...nodes.map(n=>typeof n==="string"?Object.assign(new MockNode("#text"),{textContent:n}):n));}
 replaceChildren(...nodes){this._text="";this.children=[];this.append(...nodes);}
 setAttribute(k,v){this.attrs[k]=String(v);}
 addEventListener(k,fn){(this.listeners[k]??=[]).push(fn);}
 fire(k,event={}){for(const fn of(this.listeners[k]||[]))fn(Object.assign({target:this,preventDefault(){}},event));}
 focus(){this.fire("focus");}
}
function fixture(data){const ids={};const document={getElementById:id=>ids[id]??(ids[id]=new MockNode("div")),createElement:tag=>new MockNode(tag),createTextNode:s=>Object.assign(new MockNode("#text"),{textContent:s})};ids.offsetFilter=new MockNode("input");ids.typeFilter=new MockNode("select");ids.typeFilter.value="all";const ctx=vm.createContext({document,Intl});const embedded=JSON.stringify(data).replace(/</g,"\\u003c").replace(/>/g,"\\u003e").replace(/&/g,"\\u0026");vm.runInContext(script.replace(mark,embedded),ctx);return{E:document.getElementById,run:(s)=>vm.runInContext(s,ctx)};}
const sample={a_name:"<script>alert('file A')</script>",b_name:"candidate.bin",a_size:10,b_size:12,equal_bytes:7,changed_bytes:3,added_bytes:2,removed_bytes:0,elapsed_ms:3,ranges_total:3,ranges_truncated:false,ranges:[{offset:1,length:1,kind:"changed",a_hex:"41",b_hex:"42"},{offset:4,length:2,kind:"changed",a_hex:"00 4A",b_hex:"FF 4B"},{offset:10,length:2,kind:"added",a_hex:"",b_hex:"58 59"}],buckets:[{offset:0,length:4,equal:3,changed:1,added:0,removed:0},{offset:4,length:4,equal:2,changed:2,added:0,removed:0},{offset:8,length:4,equal:2,changed:0,added:2,removed:0}]};
let {E,run}=fixture(sample);
assert.equal(E("aName").textContent,sample.a_name,"File names render as text");
assert.equal(E("status").textContent,"Different");
assert.equal(E("match").textContent,"58.3%","Denominator is max(a,b)");
assert.equal(E("equalRaw").textContent,"7 bytes");
assert.equal(E("changedRaw").textContent,"3 bytes");
assert.equal(E("addedRaw").textContent,"2 bytes");
assert.equal(E("removedRaw").textContent,"0 bytes");
assert.equal(E("span").textContent,"12 aligned offsets");
assert.equal(E("map").children.length,3);assert.equal(E("map").children[0].style.flexGrow,"4");
assert.equal(E("map").children[0].children.length,2);
assert.equal(E("map").children[0].children[0].style.height,"75%");
assert.equal(E("map").children[0].children[1].style.height,"25%");
assert.equal(E("rangeList").children.length,3);
assert.match(E("sampleOffset").textContent,/0x00000001/);
assert.equal(E("hexA").children[0].textContent,"41");assert.equal(E("hexB").children[0].textContent,"42");
assert.equal(E("hexA").children[0].className,"byte changed");
E("rangeList").children[2].fire("click");assert.equal(E("hexA").children[0].textContent,"--");assert.equal(E("hexB").children[0].textContent,"58");assert.equal(E("asciiB").textContent,"XY");
E("typeFilter").value="added";E("typeFilter").fire("change");assert.match(E("rangeFooter").textContent,/1 of 3/);
E("typeFilter").value="all";E("typeFilter").fire("change");
E("offsetFilter").value="0x5";E("offsetFilter").fire("input");assert.match(E("rangeFooter").textContent,/1 of 3/);assert.match(E("sampleOffset").textContent,/0x00000004/);
E("offsetFilter").value="not-a-number";E("offsetFilter").fire("input");assert.equal(E("offsetFilter").attrs["aria-invalid"],"true");assert.match(E("rangeList").children[0].textContent,/valid decimal/);
E("offsetFilter").value="";E("offsetFilter").fire("input");assert.equal(E("offsetFilter").attrs["aria-invalid"],"false");
E("map").children[2].fire("click");assert.equal(E("clearBucket").disabled,false);assert.equal(E("map").children[2].attrs["aria-pressed"],"true");assert.match(E("rangeFooter").textContent,/1 of 3/);assert.match(E("sampleOffset").textContent,/0x0000000A/);
E("clearBucket").fire("click");assert.equal(E("clearBucket").disabled,true);assert.match(E("rangeFooter").textContent,/3 of 3/);
assert.equal(run("parseOffset('0xFF')"),255);assert.equal(run("parseOffset(' 16 ')"),16);assert.equal(run("parseOffset('')"),null);assert.ok(Number.isNaN(run("parseOffset('1.5')")));assert.ok(Number.isNaN(run("parseOffset('9007199254740993')")));
assert.equal(run("formatBytes(1048576)"),"1 MiB");assert.equal(run("hexOffset(268435456)"),"0x10000000");
assert.equal(run("ascii(['3C','FF','20','7F'])"),"<· ·");assert.equal(run("splitHex('AA 0b <script>').join(' ')"),"AA 0B");
assert.equal(run("matchPercent({a_size:0,b_size:0,equal_bytes:0})"),"100%");
assert.equal(run("matchPercent({a_size:0,b_size:100,equal_bytes:0})"),"0%");
assert.equal(run("stateOf({changed_bytes:0,added_bytes:0,removed_bytes:0})"),"equal");
let geometry=0;for(let i=1;i<=128;i++){for(let j=0;j<=i;j++){let v=run("bucketParts({length:"+i+",equal:"+j+",changed:"+(i-j)+",added:0,removed:0}).reduce((a,p)=>a+p.fraction,0)");assert.ok(Math.abs(v-1)<1e-12);geometry++}}
let empty=fixture({...sample,a_size:0,b_size:0,equal_bytes:0,changed_bytes:0,added_bytes:0,removed_bytes:0,ranges_total:0,ranges:[],buckets:[]});
assert.equal(empty.E("status").textContent,"Identical");assert.equal(empty.E("match").textContent,"100%");assert.equal(empty.E("emptyInspector").hidden,false);assert.match(empty.E("emptyInspector").textContent,/identical/);assert.equal(empty.E("map").children[0].textContent,"Both files are empty");
let capped=fixture({...sample,ranges_total:600,ranges_truncated:true});assert.match(capped.E("rangeFooter").textContent,/Only first 3 ranges retained/);
console.log("PASS: embedding/CSP, filename injection, exact totals, byte samples/ASCII, filters, map selection, empty/capped snapshots, and "+geometry+" proportional bucket checks.");

let nav=fixture(sample);
assert.equal(nav.E("prevRange").disabled,true);
assert.equal(nav.E("nextRange").disabled,false);
nav.E("nextRange").fire("click");assert.match(nav.E("sampleOffset").textContent,/0x00000004/);
nav.E("nextRange").fire("click");assert.equal(nav.E("nextRange").disabled,true);
nav.E("prevRange").fire("click");assert.match(nav.E("sampleOffset").textContent,/0x00000004/);
nav.E("sortRanges").value="length";nav.E("sortRanges").fire("change");
assert.match(nav.E("rangeList").children[0].textContent,/0x00000004/);
nav.E("sortRanges").value="offset";nav.E("sortRanges").fire("change");
assert.match(nav.E("rangeList").children[0].textContent,/0x00000001/);
let redacted=fixture({...sample,redacted:true,a_name:"File A",b_name:"File B",ranges:sample.ranges.map(r=>({...r,a_hex:"",b_hex:""}))});
assert.equal(redacted.E("privacyBadge").hidden,false);
assert.match(redacted.E("sampleNote").textContent,/redacted/i);
assert.equal(redacted.E("hexA").children.length,0);

let min=fixture(sample);
assert.equal(min.E("resetFilters").disabled,true);
min.E("minLengthFilter").value="2";min.E("minLengthFilter").fire("input");
assert.match(min.E("rangeFooter").textContent,/2 of 3/);
assert.equal(min.E("sampleLength").textContent,"2 bytes");
min.E("typeFilter").value="changed";min.E("typeFilter").fire("change");
assert.match(min.E("rangeFooter").textContent,/1 of 3/);
min.E("offsetFilter").value="5";min.E("offsetFilter").fire("input");
min.E("map").children[1].fire("click");
assert.match(min.E("rangeFooter").textContent,/1 of 3/);
min.E("sortRanges").value="length";min.E("sortRanges").fire("change");
min.E("minLengthFilter").value="-1";min.E("minLengthFilter").fire("input");
assert.equal(min.E("minLengthFilter").attrs["aria-invalid"],"true");
assert.match(min.E("rangeList").children[0].textContent,/valid minimum/i);
assert.equal(min.E("emptyInspector").hidden,false);
assert.equal(min.E("resetFilters").disabled,false);
min.E("resetFilters").fire("click");
assert.equal(min.E("minLengthFilter").value,"");
assert.equal(min.E("offsetFilter").value,"");
assert.equal(min.E("typeFilter").value,"all");
assert.equal(min.E("sortRanges").value,"offset");
assert.equal(min.E("minLengthFilter").attrs["aria-invalid"],"false");
assert.equal(min.E("clearBucket").disabled,true);
assert.match(min.E("rangeFooter").textContent,/3 of 3/);
assert.equal(min.E("resetFilters").disabled,true);
for(const v of ["+1","1.5","1e3","0x10","9007199254740993"]){min.E("minLengthFilter").value=v;min.E("minLengthFilter").fire("input");assert.equal(min.E("minLengthFilter").attrs["aria-invalid"],"true",v);}
min.E("minLengthFilter").value="0";min.E("minLengthFilter").fire("input");assert.match(min.E("rangeFooter").textContent,/3 of 3/);
console.log("PASS: minimum-length filter, combined filters, reset and invalid input.");

let old=fixture(sample);assert.equal(old.E("advancedSummary").hidden,true);
let advanced=fixture({...sample,first_diff_offset:1,last_diff_offset:11,longest_diff_run:2,a_crc32:"CBF43926",b_crc32:"00000000",ranges_truncated:true,ranges_total:600});
assert.equal(advanced.E("advancedSummary").hidden,false);
assert.equal(advanced.E("diffSpan").hidden,false);
assert.match(advanced.E("firstDiff").textContent,/0x00000001/);
assert.match(advanced.E("lastDiff").textContent,/0x0000000B/);
assert.equal(advanced.E("longestDiff").textContent,"2 bytes");
assert.equal(advanced.E("checksums").hidden,false);
assert.equal(advanced.E("crcA").textContent,"CBF43926");assert.equal(advanced.E("crcB").textContent,"00000000");
let identical=fixture({...sample,first_diff_offset:null,last_diff_offset:null,longest_diff_run:0,a_crc32:null,b_crc32:null});
assert.equal(identical.E("advancedSummary").hidden,false);
assert.equal(identical.E("firstDiff").textContent,"None");assert.equal(identical.E("lastDiff").textContent,"None");
assert.equal(identical.E("longestDiff").textContent,"0 bytes");assert.equal(identical.E("checksums").hidden,true);
let huge=fixture({...sample,first_diff_offset:9007199254740992,last_diff_offset:9007199254740992,longest_diff_run:9007199254740992});
assert.match(huge.E("firstDiff").textContent,/precision/i);assert.match(huge.E("lastDiff").textContent,/precision/i);assert.match(huge.E("longestDiff").textContent,/precision/i);
let crcOnly=fixture({...sample,a_crc32:"AABBCCDD",b_crc32:null});
assert.equal(crcOnly.E("advancedSummary").hidden,false);assert.equal(crcOnly.E("diffSpan").hidden,true);assert.equal(crcOnly.E("crcB").textContent,"Unavailable");
console.log("PASS: optional whole-file summary, inclusive offsets, longest run, checksums and safe-integer precision.");
let redactedHash=fixture({...sample,redacted:true,a_crc32:"12345678",b_crc32:"87654321"});assert.equal(redactedHash.E("checksums").hidden,true);assert.equal(redactedHash.E("advancedSummary").hidden,true);
