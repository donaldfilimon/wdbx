/** Read both records in one transaction on the test page's disposable origin. */
export function storedWorkspace(page) {
  return page.evaluate(
    () =>
      new Promise((resolve, reject) => {
        const open = indexedDB.open('wdbx-specimen-studio');
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
          const db = open.result;
          const tx = db.transaction('workspace');
          const store = tx.objectStore('workspace');
          const active = store.get('active');
          const network = store.get('network');
          tx.oncomplete = () =>
            resolve({ active: active.result, network: network.result });
          tx.onabort = () => reject(tx.error);
          db.close();
        };
      }),
  );
}
