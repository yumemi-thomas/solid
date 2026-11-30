// solid-fuzz seed 0x5eed, iteration 695 (shrunk): a value that folds to "" is no child; legacy
// inserted it as a hole. An intended difference: simplification-batch-6.md step 1.
const x="",i=class{r(){return<video>{`${x}`}<Other h={l}>{}<n e={p}/><summary><template></template>{}<h1 f={(e)}></h1></summary></Other><c/></video>}}
