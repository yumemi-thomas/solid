// solid-fuzz seed 0x5eed, iteration 995 (shrunk): a hydration key temp; legacy declared it in a
// function body its walk entered first. An intended difference: docs/simplification.md step 16.
const h=<v s={()=><b/>}m={function(){return<i>{}</i>}}/>
export const o=(<view></view>)(<Comp></Comp>)
