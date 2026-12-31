  // ------------------------------------------------- what the search is for
  //
  // Files, or a hidden private folder by its password: chosen in Settings, so
  // that an ordinary search is never a try of a password. A hidden folder is
  // said nowhere: its password typed in a private search has the way in appear
  // under it, without Enter, once the typing stops.
  const LOOK_AFTER = 900;
  const SHORTEST = 4;
  let lookTimer = 0;
  let lookTurn = 0;
  let privately = false;
  let searchPlain = null;

  // The words that `input` searches files for.
  function searched(input) { return privately ? '' : input.value; }

  function searchLine(place, words) {
    const line = document.createElement('span');
    line.className = 'help';
    line.textContent = words;
    const back = document.createElement('button');
    back.type = 'button';
    back.textContent = t('Search files again');
    back.addEventListener('click', function () { searchFor({ private: 'false' }); });
    place.replaceChildren(line, back);
    place.hidden = false;
  }

  // Say what the search is for, or ask; whoever draws it is told.
  async function searchFor(choice) {
    let said;
    try { said = await api('POST', '/api/private/search', choice || {}); } catch (e) { return null; }
    if (searchPlain) { searchPlain(said.private); }
    return said;
  }

  function waited(seconds) {
    return seconds < 60 ? t('{n} s').replace('{n}', seconds) : t('{n} min').replace('{n}', Math.ceil(seconds / 60));
  }

  // `input` searches with `search`, or opens hidden folders with `into`.
  function setupSearch(input, place, into, search) {
    const plain = { hint: input.placeholder, name: input.getAttribute('aria-label') };
    searchPlain = function (now) {
      const was = privately;
      privately = now;
      clearTimeout(lookTimer);
      lookTurn += 1;
      input.classList.toggle('secret', now);
      const hint = t('Password of a hidden folder');
      input.placeholder = now ? hint : plain.hint;
      input.setAttribute('aria-label', now ? hint : plain.name || '');
      place.replaceChildren();
      place.hidden = true;
      if (now) { searchLine(place, t('The search opens hidden folders. It searches no file.')); }
      if (was !== now) { input.value = ''; search(); }
    };
    input.addEventListener('input', function () {
      if (privately) { lookHidden(input, place, into); } else { search(); }
    });
    searchFor();
  }

  function lookHidden(input, place, into) {
    clearTimeout(lookTimer);
    const mine = ++lookTurn;
    searchLine(place, t('The search opens hidden folders. It searches no file.'));
    const words = input.value;
    if (words.length < SHORTEST) { return; }
    lookTimer = setTimeout(async function () {
      let reply;
      try {
        reply = await api('POST', '/api/private/look', { words: words });
      } catch (e) { if (mine === lookTurn) { searchLine(place, e.message); } return; }
      if (mine !== lookTurn) { return; }
      // The session is over: what was typed is no search of files either.
      if (!reply.private) { searchPlain(false); return; }
      if (reply.wait) { searchLine(place, t('Too many tries. Wait {time} before the next.').replace('{time}', waited(reply.wait))); return; }
      reply.found.forEach(function (folder) {
        const button = document.createElement('button');
        button.type = 'button';
        button.className = 'primary';
        button.textContent = t('Open the private folder {title}').replace('{title}', folder.title);
        button.addEventListener('click', function () {
          input.value = '';
          searchPlain(true);
          into(folder.id);
        });
        place.append(button);
      });
    }, LOOK_AFTER);
  }

  function toPrivate(id) { location.href = '/private#folder=' + id; }

  // The choice itself, in Settings.
  function setupSearchChoice(input, place, search) {
    const boxes = Array.from(document.querySelectorAll('input[name="search-for"]'));
    const keep = $('st-search-keep');
    function shown(now) {
      boxes.forEach(function (box) { box.checked = (box.value === 'private') === now; });
      $('st-search-keep-line').hidden = !now;
      if (!now) { keep.checked = false; }
    }
    async function choose() {
      const now = boxes.some(function (box) { return box.checked && box.value === 'private'; });
      const said = await searchFor({ private: String(now), keep: String(now && keep.checked) });
      if (said) { keep.checked = said.keep; }
    }
    setupSearch(input, place, toPrivate, search);
    const field = searchPlain;
    searchPlain = function (now) { field(now); shown(now); };
    boxes.concat([keep]).forEach(function (box) { box.addEventListener('change', choose); });
    searchFor().then(function (said) { if (said) { keep.checked = said.keep; } });
  }
