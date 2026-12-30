  // --------------------------------------------------------------- the start
  const HIDDEN_FOR = 60 * 1000;

  function press(id, what) { $(id).addEventListener('click', function () { attempt(what); }); }

  async function shut() {
    await inside('/close');
    leave();
    await reload();
  }

  async function open(id) {
    leave();
    folder = { id: id };
    await reload();
    await offerWaiting();
  }

  function setupFolders() {
    press('new', makeOne);
    press('destroy', destroyOld);
    press('edit', editOne);
    press('shut', shut);
    press('back', function () {
      if (at) { at = at.slice(0, Math.max(0, at.lastIndexOf('/'))); draw(); return undefined; }
      leave();
      return reload();
    });
    press('see-trash', function () { inTrash = !inTrash; at = ''; chosen.clear(); draw(); });
    $('hides-new').addEventListener('change', function () {
      attempt(function () { return call('/default', { hidden: String($('hides-new').checked) }); });
    });
  }

  function setupFiles() {
    press('do-out', moveOut);
    press('do-move', moveTo);
    press('do-rename', rename);
    press('do-trash', function () { return onChosen('/trash'); });
    press('do-restore', function () { return onChosen('/restore'); });
    press('do-delete', deleteForGood);
    press('do-none', function () { chosen.clear(); draw(); });
    press('add', addFiles);
    press('adding-no', function () { $('adding').close(); });
    press('adding-yes', function () { $('adding').close(); return moveIn(Array.from(toAdd)); });
    press('send', function () { picking = true; $('send-files').click(); });
    $('send-files').addEventListener('change', function () {
      const sent = Array.from($('send-files').files);
      $('send-files').value = '';
      attempt(function () { return sendFiles(sent); });
    });
    press('viewer-close', closeViewer);
    $('viewer').addEventListener('cancel', closeViewer);
    press('viewer-save', save);
  }

  // The files to add are chosen in a window of the system, which hides this one.
  let picking = false;

  // Left alone, the folders close: on the screen at once, and in memory.
  function setupClosing() {
    let away = 0;
    document.addEventListener('visibilitychange', function () {
      clearTimeout(away);
      if (document.hidden && picking) { return; }
      if (!document.hidden) {
        picking = false;
        if (folder) { attempt(reload); }
        return;
      }
      away = setTimeout(function () {
        leave();
        draw();
        call('/close').catch(function () { /* it closes by itself */ });
      }, HIDDEN_FOR);
    });
  }

  function start() {
    // Before the key is read: that empties the address.
    const asked = /(?:^#|&)folder=([0-9a-f]{32})$/.exec(location.hash);
    readToken();
    if (location.hash) { history.replaceState(null, '', location.pathname); }
    setupLanguage();
    setupFolders();
    setupFiles();
    setupClosing();
    $('find').addEventListener('input', function () {
      draw();
      lookHidden($('find'), $('hidden-found'), function (id) { attempt(function () { return open(id); }); });
    });
    attempt(async function () {
      waiting = (await call('/chosen')).chosen;
      if (asked) { await open(asked[1]); } else { await reload(); }
      if (waiting.length && !folder) { tell(t('Open the private folder these files go in.')); }
    });
  }

  document.addEventListener('DOMContentLoaded', start);
}());
