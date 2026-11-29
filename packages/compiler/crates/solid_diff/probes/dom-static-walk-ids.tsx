// Static children still spend an `_el$` number when a later sibling has an expression attribute.
export const before = <my-element><span>a</span>text<b hidden={true}>b</b></my-element>;
export const after = <my-element>numbered after the walks</my-element>;
export const deep = <div><p><i data-x={"y"}>deep</i></p>text</div>;
export const marker = <my-element>{"value"}<span title={`t`}>t</span></my-element>;
