// solid-fuzz seed 0x5eed, iteration 700 (shrunk): a nested one-part SSR template's ref temp is
// assigned before its name; legacy dropped it. An intended difference: docs/simplification.md step 9.
k?<html c={["",{}]}><svg>{b()}{/ /}</svg></html>:<section k={()=>(t()+1)}t={a??""}>{(<Show n={m}>{()=><e l={1&<b/>}/>}</Show>)}<slot p={{}}><i e=""/><h1></h1></slot><b>{""}</b></section>
export function C(){return<textarea value={(()=>{})?<t ref={l}/>:n?<i o={[]}r={["",{}]}>{/ /}</i>:(()=><b></b>)&<g y={p}/>}><e/><slot c={n}e="">{/**/((m)><For h={t}>{()=><li c={{}}s={{}}l={e}><b/></li>}</For>)}<Ui.Button r={()=><i></i>}>{(<b/>)}</Ui.Button></slot></textarea>}
