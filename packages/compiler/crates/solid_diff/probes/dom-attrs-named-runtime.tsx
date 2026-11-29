// Attributes written at runtime by name, whatever their value: an earlier sibling then needs a
// walk of its own (Babel's `detectExpressions`); a string style too when styles are not inlined.
export const textContent = <div><b /><i textContent="x" /></div>;
export const innerHTML = <div><b /><i innerHTML="<u>x</u>" /></div>;
export const innerText = <div><b /><i innerText /></div>;
export const prop = <div><b /><i prop:title="x" /></div>;
export const select = <div><b /><select value="x" /></div>;
export const stateful = <div><b /><input value="x" defaultValue="y" /></div>;
export const style = <div><b /><i style="color: red" /><i style={"top: 0"} /></div>;
