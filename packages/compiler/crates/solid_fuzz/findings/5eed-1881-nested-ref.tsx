// solid-fuzz seed 0x5eed, iteration 1881 (shrunk): a nested one-part SSR template keeps its ref
// temp; legacy dropped it. An intended difference: docs/simplification.md step 9.
()=>{(<div s=""><Checkbox.RootProvider c={x}><Checkbox.Control s={s}><Checkbox.Indicator c={r}></Checkbox.Indicator></Checkbox.Control></Checkbox.RootProvider>{c?(<button e=""k={()=>(e)}s={b}></button>):(<button e=""onC={()=>d()}ref={t}></button>)}</div>)}
