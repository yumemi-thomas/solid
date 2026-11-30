const x="",i=class{r(){return<video>{t}{`${x}`}<Other h={l}>{}<n e={p}/><summary><template></template>{}<h1 f={(e)}></h1></summary></Other><c/></video>}}//// solid-fuzz finding (seed 0x4, iteration 59817): a value that folds to "" is no child (Babel),
// so `{t}` and `<Other>` are adjacent holes; legacy left a marker claimed for it undeclared.
