// Two styles in one owner is an error, reported at the second.
export const view = <><style>.a {}</style><style>.b {}</style><div /></>;
