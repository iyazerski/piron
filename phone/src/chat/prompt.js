export const images = {
  maxImages: 8, maxEdge: 1600, keepBytes: 1 << 20, jpegQuality: 85,
  types: ["image/png", "image/jpeg", "image/gif", "image/webp"],
};

export function fileRef(path) {
  const ticks = "`".repeat(1 + Math.max(0, ...(path.match(/`+/g) || []).map(run => run.length)));
  const pad = /^[` ]|[` ]$/.test(path) ? " " : "";
  return `@${ticks}${pad}${path}${pad}${ticks}`;
}

export function completionWord(before) {
  return /(?:^|\s)(@(?!`)\S*|[$/][\p{L}\p{N}_:-]*)$/u.exec(before)?.[1];
}
