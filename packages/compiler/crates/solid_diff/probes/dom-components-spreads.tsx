import { props, other, extra } from "./p";

export const a = <Comp {...props} />;
export const b = <Comp {...props.rest} />;
export const c = <Comp a="1" {...props} b={other.b} {...other.c} />;
export const d = <Comp {...props} {...other} />;
export const e = <Comp {...extra()} x="1">child</Comp>;
export const f = <Comp {...props}>{other.child}</Comp>;
