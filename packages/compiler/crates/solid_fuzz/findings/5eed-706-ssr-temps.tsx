// solid-fuzz seed 0x5eed, iteration 706 (shrunk): a return root's temps; legacy declared them in
// the attribute arrow its walk entered first. An intended difference: docs/simplification.md step 16.
function C(){return<li a={()=>l&<style t={n}s={[{b:s.b}]}></style>}t={b}><Dynamic t={s}a={1}></Dynamic><label o={n}e={{r:s(),"":""}}><my-element d=""f={(e)}k={()=>(1)}>{/ /}</my-element>{}</label>{}</li>}
