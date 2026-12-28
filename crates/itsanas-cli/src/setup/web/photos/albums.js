  // ------------------------------------------------- albums and favourites
  function change(what, rows) {
    return (async function () {
      let answer = {};
      let asked = what;
      for (const paths of batches(rows)) {
        answer = await api('POST', '/api/photos/album', { album: JSON.stringify(Object.assign({ paths: paths }, asked)) });
        // An album is made once, then added to.
        if (asked.do === 'create') { asked = { do: 'add', id: answer.id }; }
      }
      return answer;
    }());
  }

  async function favourite(rows, on) {
    await change({ do: on ? 'add' : 'remove', id: FAVOURITES }, rows);
    await reload();
  }

  function drawAlbums() {
    const place = $('albums');
    place.replaceChildren();
    const make = document.createElement('button');
    make.type = 'button';
    make.textContent = t('New album');
    make.addEventListener('click', function () {
      attempt(async function () {
        const name = await askName(t('New album'), t('Create'), '');
        if (!name) { return; }
        await change({ do: 'create', name: name }, []);
        await reload();
      });
    });
    albums.forEach(function (album) {
      if (album.id === FAVOURITES) { return; }
      place.append(card(shots[album.of[0]], album.name + (sharedLine(album) ? ' ⇄' : ''), album.of.length, function () {
        openAlbum = album.id;
        window.scrollTo(0, 0);
        draw();
      }));
    });
    place.append(make);
  }

  // Ask for a name, and with `choices` offer the albums there are: the name,
  // the album chosen, or null.
  function askName(title, yes, name, choices) {
    const dialog = $('ask');
    $('ask-title').textContent = title;
    $('ask-yes').textContent = yes;
    $('ask-name').value = name;
    const list = $('ask-list');
    list.replaceChildren();
    list.hidden = !choices || !choices.length;
    return new Promise(function (done) {
      let answer = null;
      (choices || []).forEach(function (album) {
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = album.name;
        button.addEventListener('click', function () { answer = album; dialog.close(); });
        list.append(button);
      });
      $('ask-form').onsubmit = function () { answer = $('ask-name').value.trim() || null; };
      $('ask-no').onclick = function () { dialog.close(); };
      dialog.onclose = function () { done(answer); };
      dialog.showModal();
      if (list.hidden) { $('ask-name').focus(); }
    });
  }

  async function addToAlbum(rows) {
    const there = albums.filter(function (album) { return album.id !== FAVOURITES && mayAdd(album); });
    const answer = await askName(t('Add to an album'), t('Create'), '', there);
    if (!answer) { return; }
    const isNew = typeof answer === 'string';
    await change(isNew ? { do: 'create', name: answer } : { do: 'add', id: answer.id }, rows);
    chosen.clear();
    await reload();
    tell(t('{n} in the album {name}.').replace('{n}', rows.length).replace('{name}', isNew ? answer : answer.name));
  }

  function chosenRows() { return shots.filter(function (shot) { return chosen.has(shot.path); }); }

  function setupAlbums() {
    $('album-back').addEventListener('click', function () { openAlbum = ''; chosen.clear(); draw(); });
    $('album-rename').addEventListener('click', function () {
      attempt(async function () {
        const album = albumOf(openAlbum);
        const name = await askName(t('Rename'), t('Rename'), album.name);
        if (!name || name === album.name) { return; }
        await change({ do: 'rename', id: album.id, name: name }, []);
        await reload();
      });
    });
    $('album-delete').addEventListener('click', function () {
      attempt(async function () {
        const isShared = sharedLine(albumOf(openAlbum)) !== '';
        if (!window.confirm(isShared ? t('Delete this album? It is shared no more; you both keep the photos you have.') : t('Delete this album? Its photos stay where they are.'))) { return; }
        await change({ do: 'delete', id: openAlbum }, []);
        openAlbum = '';
        await reload();
      });
    });
    const onChosen = function (id, act) {
      $(id).addEventListener('click', function () { attempt(function () { return act(chosenRows()); }); });
    };
    onChosen('chosen-favourite', async function (rows) {
      await favourite(rows, !rows.every(isFavourite));
    });
    onChosen('chosen-album', addToAlbum);
    onChosen('chosen-out', async function (rows) {
      await change({ do: 'remove', id: openAlbum }, rows);
      chosen.clear();
      await reload();
    });
    onChosen('chosen-save', save);
    onChosen('chosen-trash', discard);
    $('chosen-none').addEventListener('click', function () { chosen.clear(); drawChosen(); });
  }
