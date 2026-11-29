// Invalid markup in a component prop's JSX.
declare const Comp: any;
export const a = <Comp header={<a href="#"><a href="#">nested</a></a>} />;
