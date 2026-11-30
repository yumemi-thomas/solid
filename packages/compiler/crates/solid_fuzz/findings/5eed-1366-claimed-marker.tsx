// solid-fuzz seed 0x5eed, iteration 1366 (shrunk): a hole claimed a folded value its run inserts as
// its marker; legacy never declared it. An intended difference: docs/simplification.md step 8.
const x="",m=o=<For h={p}>{()=><li>{{}}{`${x}`}<n t={(()=>{})}e=""/>{(()=><h1 r={(e)()}l={o??""}s={{}}>{{}}</h1>)}</li>}</For>
