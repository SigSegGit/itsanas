  // --------------------------------------------------------------- the start
  function setView(next) {
    view = next;
    openAlbum = '';
    chosen.clear();
    say('');
    tell('');
    window.scrollTo(0, 0);
    draw();
    if (view === 'alike') { attempt(findAlike); }
  }

  function start() {
    readToken();
    setupLanguage();
    setupViewer();
    setupAlbums();
    setupSharing();
    setupImport();
    document.querySelectorAll('#views button').forEach(function (button) {
      button.addEventListener('click', function () { setView(button.dataset.view); });
    });
    $('jump').addEventListener('change', jumpTo);
    let typing = 0;
    $('find').addEventListener('input', function () {
      lookHidden($('find'), $('hidden-found'), toPrivate);
      clearTimeout(typing);
      typing = setTimeout(function () { chosen.clear(); draw(); }, 200);
    });
    let waiting = false;
    window.addEventListener('scroll', function () {
      if (waiting) { return; }
      waiting = true;
      requestAnimationFrame(function () { waiting = false; drawInSight(); });
    }, { passive: true });
    let width = window.innerWidth;
    window.addEventListener('resize', function () {
      if (window.innerWidth === width) { drawInSight(); return; }
      width = window.innerWidth;
      draw();
    });
    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape' && chosen.size && !$('viewer').open && !$('ask').open) { chosen.clear(); drawChosen(); }
    });
    // An iPhone's web view keeps no download.
    if (/iPhone|iPad/.test(navigator.userAgent)) {
      $('import').hidden = true;
      $('viewer-save').hidden = true;
      $('chosen-save').hidden = true;
    }
    tell(t('Reading the account…'));
    attempt(reload).then(function () { tell(''); });
  }

  document.addEventListener('DOMContentLoaded', start);
}());
