// Holes: every marker an insert can take, and the walks to them.
declare const a: () => string, b: () => string, props: { x: string; y: string };
export const alone = <div>{a()}</div>;
export const afterText = <div>text {a()}</div>;
export const beforeText = <div>{a()} text</div>;
export const boxed = <div>before {a()} after</div>;
export const boxedRun = <div>before {a()}{b()} after</div>;
export const twoSlots = <div>{a()}{b()}</div>;
export const twoSeparated = <div>{a()} and {b()}</div>;
export const slotsAroundElement = <div>{a()}<span>mid</span>{b()}</div>;
export const slotBeforeElement = <div>{a()}<span>next</span></div>;
export const slotAfterElement = <div><span>prev</span>{a()}</div>;
export const lastAfterElements = <ul><li>one</li><li>two</li>{props.x}</ul>;
export const whitespaceRun = (
  <div>
    {a()}
    {b()}
  </div>
);
export const emptyBetween = <div>{a()}{/* gap */}{b()}</div>;
export const nested = <div><p>{a()}</p><p>text {b()} more</p><section><span>{props.y}</span></section></div>;
export const deep = <div><div><div><i>{a()}</i></div></div></div>;
export const many = <p>{a()} - {b()} - {props.x} - {props.y}</p>;
export const spaceOnly = <div> {a()} </div>;
export const pre = <pre>{"\n"}{a()}</pre>;
export const voidSibling = <div><br />{a()}<hr /></div>;
