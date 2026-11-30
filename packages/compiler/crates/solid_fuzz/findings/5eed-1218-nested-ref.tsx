// solid-fuzz seed 0x5eed, iteration 1218 (shrunk): a nested one-part SSR template's ref temp is
// assigned before its name; legacy dropped it. An intended difference: docs/simplification.md step 9.
class{r(){<my-element i="">{/**/a&<l ref={()=>n}C={(1)}/>}{}</my-element>}}
