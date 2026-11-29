// solid-fuzz finding (seed 0x1, iterations 66060, 66080, 66122): a child property's arrow in an
// attribute group is unwrapped (Babel's `unwrapExpressionArrow`), so legacy's walk meets the
// root in its body as a plain expression, not in a function.
<t textContent={() => <Comp>{x & <b />}</Comp>} r={<p>{u & <i />}</p>} />;
