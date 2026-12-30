  // --------------------------------------- hidden private folders in a search
  //
  // A hidden folder is said nowhere: its password, typed in a search, has the
  // way in appear under it, without Enter. Asked apart from the search, once the
  // typing stops, so that a search is never slower for it; what is found or not
  // counts the same in private/tries.rs.
  const LOOK_AFTER = 900;
  const SHORTEST = 12;
  let lookTimer = 0;
  let lookTurn = 0;

  function lookHidden(input, place, into) {
    clearTimeout(lookTimer);
    const mine = ++lookTurn;
    place.replaceChildren();
    place.hidden = true;
    const words = input.value;
    if (words.length < SHORTEST) { return; }
    lookTimer = setTimeout(async function () {
      let reply;
      try {
        reply = await api('POST', '/api/private/look', { words: words });
      } catch (e) { return; /* the search says what is wrong */ }
      if (mine !== lookTurn) { return; }
      reply.found.forEach(function (folder) {
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = t('Open the private folder {title}').replace('{title}', folder.title);
        button.addEventListener('click', function () {
          input.value = '';
          place.replaceChildren();
          place.hidden = true;
          into(folder.id);
        });
        place.append(button);
      });
      place.hidden = !reply.found.length;
    }, LOOK_AFTER);
  }

  function toPrivate(id) { location.href = '/private#folder=' + id; }
