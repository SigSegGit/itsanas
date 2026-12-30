  // -------------------------------------------------------- what is moved in
  let addingAt = '';
  const toAdd = new Set();

  function drawAdding() { $('adding-yes').disabled = !toAdd.size; }

  async function browse(where) {
    const there = await call('/level', { at: where });
    addingAt = where;
    const list = $('adding-list');
    list.replaceChildren();
    $('adding-at').textContent = where || t('Your files');
    if (where) {
      list.append(rowOf('⬆ ' + t('Back'), '', function () { attempt(function () { return browse(where.slice(0, Math.max(0, where.lastIndexOf('/')))); }); }));
    }
    function add(path, name, much, act) {
      const item = rowOf(name, much, act);
      const box = document.createElement('input');
      box.type = 'checkbox';
      box.checked = toAdd.has(path);
      box.setAttribute('aria-label', t('Choose') + ' ' + name);
      box.addEventListener('change', function () {
        if (box.checked) { toAdd.add(path); } else { toAdd.delete(path); }
        drawAdding();
      });
      item.prepend(box);
      list.append(item);
      return box;
    }
    there.folders.forEach(function (one) {
      add(one.path + '/', '📁 ' + one.name, counted(one.files, one.size), function () { attempt(function () { return browse(one.path); }); });
    });
    there.files.forEach(function (one) {
      const box = add(one.path, lastOf(one.path), sized(one.size), function () { box.click(); });
    });
  }

  async function moveIn(paths) {
    const all = paths.join('\n');
    const copies = (await call('/copies', { paths: all })).said;
    if (copies) {
      const yes = await askText({
        title: t('Move them in anyway?'),
        help: copies.split('\n').map(said).join('\n'),
        yes: t('Move in'),
        value: '',
      });
      if (yes === null) { return; }
    }
    const words = await follow('/take', { id: folder.id, into: at, paths: all, known: 'true' });
    await reload();
    tell(words);
  }

  async function addFiles() {
    toAdd.clear();
    drawAdding();
    await browse(addingAt);
    $('adding').showModal();
  }

  // The files chosen on the Files screen of an app, once a folder is open.
  let waiting = [];

  async function offerWaiting() {
    if (!waiting.length || !folder) { return; }
    const paths = waiting;
    waiting = [];
    const yes = await askText({
      title: t('Move into {title}?').replace('{title}', folder.title),
      help: $('adding').querySelector('.help').textContent + '\n' + t('Chosen:') + ' ' + paths.length,
      yes: t('Move in'),
      value: '',
    });
    if (yes !== null) { await moveIn(paths); }
  }

  // Sealed on this machine as they come, a piece at a time.
  const PIECE = 1024 * 1024;

  async function sendOne(file) {
    const name = at ? at + '/' + file.name : file.name;
    const coming = await inside('/begin', { name: name, made: Math.floor(file.lastModified / 1000) });
    for (let from = 0; from < file.size; from += PIECE) {
      const response = await fetch('/api/private/piece/' + coming.word, {
        method: 'POST',
        headers: { 'X-Itsanas-Token': token },
        cache: 'no-store',
        credentials: 'omit',
        body: file.slice(from, from + PIECE),
      });
      if (!response.ok) { throw new Error(said((await response.json()).error)); }
      tell(file.name + ' · ' + Math.floor(100 * from / file.size) + ' %');
    }
    await call('/end', { word: coming.word });
  }

  async function sendFiles(sent) {
    try {
      for (let next = 0; next < sent.length; next++) { await sendOne(sent[next]); }
    } finally {
      tell('');
      await reload();
    }
  }
