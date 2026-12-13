export function base64ToArrayBuffer(base64: string): ArrayBuffer {
  const binaryString = atob(base64);
  const bytes = new Uint8Array(binaryString.length);
  for (let i = 0; i < binaryString.length; i++) {
    bytes[i] = binaryString.charCodeAt(i);
  }
  return bytes.buffer;
}

export function downloadMaterialListCSV(blockCounts: Record<string, number>) {
  const csvContent = Object.entries(blockCounts)
    .sort(([, a], [, b]) => b - a)
    .map(([key, val]) => `${key},${val}`)
    .join("\n");
  const blob = new Blob([csvContent], { type: "text/csv" });
  const url = window.URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = "MaterialList.csv";
  a.click();
  window.URL.revokeObjectURL(url);
}
