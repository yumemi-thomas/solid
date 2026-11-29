// Invalid markup in a component's child and in a prop: each is a root of its own.
declare const Comp: any;
export const a = <Comp header={<span>fine</span>}><p><div>block</div></p></Comp>;
