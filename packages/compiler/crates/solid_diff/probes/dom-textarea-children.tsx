// A textarea's literal default value drops its children: a hole there is refused (its value
// would be dropped with it).
declare function sig(): any;
export const a = <textarea value="kept">{sig()}</textarea>;
