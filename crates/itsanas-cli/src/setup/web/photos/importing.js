  // ------------------------------------------------------ a folder brought in
  //
  // Looked at first, then done a stretch at a time: a page closed half-way
  // loses nothing, and the same folder asked again goes on from there.
  let importing = false;

  function importForm() {
    return { folder: $('import-folder').value.trim(), albums: String($('import-albums').checked) };
  }

  function importSays(text) { $('import-said').textContent = text; }

  function filled(text, values) {
    return Object.keys(values).reduce(function (said, key) { return said.replace('{' + key + '}', values[key]); }, text);
  }

  function notRead(far) { return t('Not read: {n}.').replace('{n}', far.failed) + ' ' + far.why.join(', '); }

  async function lookInside() {
    $('import-go').hidden = true;
    if (!importForm().folder) { return; }
    importSays(t('Reading the folder…'));
    const form = importForm();
    let found = { still: true };
    while (found.still) {
      found = await api('POST', '/api/photos/import', form);
      if (!$('importing').open) { return; }
    }
    const lines = [filled(t('{files} files, {size}, of which {photos} photos and films.'), {
      files: found.files, size: sized(found.bytes), photos: found.photos
    })];
    if (found.takeout) { lines.push(t('An archive of Google Photos: its dates, albums and favourites come along.')); }
    if (found.missing.length) { lines.push(t('Parts of the archive are not there: {names}.').replace('{names}', found.missing.join(', '))); }
    if (found.undated) { lines.push(t('Photos without a date: {n}. The part of the archive that says it may be missing; they get theirs when it is imported.').replace('{n}', found.undated)); }
    if (found.due) { lines.push(t('Photos of the account that get their date from it: {n}.').replace('{n}', found.due)); }
    if (found.albums) { lines.push(t('Albums: {n}.').replace('{n}', found.albums)); }
    if (found.left_out) { lines.push(t('Left out: {n} (links, system files, Google’s trash).').replace('{n}', found.left_out)); }
    if (found.beside) { lines.push(t('Only the archives of Google are read there: {n} other files and folders beside them stay out.').replace('{n}', found.beside)); }
    if (found.failed) { lines.push(notRead(found)); }
    lines.push(t('They go into the folder {name} of the account.').replace('{name}', found.into));
    importSays(lines.join(' '));
    $('import-go').hidden = !found.files && !found.due;
  }

  async function bringIn() {
    importing = true;
    $('import-go').hidden = true;
    $('import-pick').disabled = true;
    const bar = $('import-bar');
    bar.hidden = false;
    bar.removeAttribute('value');
    const form = importForm();
    try {
      let far = { left: 1 };
      while (importing && far.left) {
        far = await api('POST', '/api/photos/import/go', form);
        bar.max = Math.max(far.files, 1);
        bar.value = far.files - far.left;
        importSays(filled(t('Brought in: {done}. There already: {same}. To go: {left}.'), far));
      }
      if (far.undated) {
        importSays($('import-said').textContent + ' ' + t('Brought in without their date: {n}.').replace('{n}', far.undated));
      }
      if (far.dated) {
        importSays($('import-said').textContent + ' ' + t('Got their date: {n}.').replace('{n}', far.dated));
      }
      if (far.failed) {
        importSays($('import-said').textContent + ' ' + notRead(far));
      }
      await reload();
    } finally {
      importing = false;
      bar.hidden = true;
      $('import-pick').disabled = false;
    }
  }

  // What goes wrong is said in the window, which covers the page's own line.
  async function inWindow(what) {
    try { await what(); } catch (error) { importSays(error.message); }
  }

  function setupImport() {
    $('import').addEventListener('click', function () { $('importing').showModal(); });
    $('import-close').addEventListener('click', function () { $('importing').close(); });
    // Closed, it stops after the stretch under way.
    $('importing').addEventListener('close', function () { importing = false; });
    $('import-pick').addEventListener('click', function () {
      inWindow(async function () {
        const answer = await api('POST', '/api/pick', { start: $('import-folder').value.trim() });
        if (answer.path) { $('import-folder').value = answer.path; await lookInside(); }
      });
    });
    const again = function () { inWindow(lookInside); };
    $('import-folder').addEventListener('change', again);
    $('import-albums').addEventListener('change', again);
    $('import-go').addEventListener('click', function () { inWindow(bringIn); });
  }

