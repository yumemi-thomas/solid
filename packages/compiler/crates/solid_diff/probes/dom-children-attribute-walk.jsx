// solid-fuzz finding (seed 0x5eed, iteration 79467): a `children` expression attribute beside JSX
// children counts for Babel's `detectExpressions`: the element gets a walk name (pruned).
<module c={n}><module children={n}>H</module></module>;
s = <m n={n} />;
