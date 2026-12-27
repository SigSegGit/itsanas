  // The photo library of an iPhone (Roll.swift, phone/roll.rs): whether it goes
  // to the account, how far it is, and freeing the phone of what is there.
  let rollShown = null;

  function rollSentence(library) {
    if (library.access === 'none') {
      return t('iOS does not let ITSaNAS see your photos. Allow all of them in its settings.');
    }
    const said = [];
    if (library.access === 'some') {
      said.push(t('iOS shows ITSaNAS only the photos you picked.'));
    }
    if (!library.on) { return said.join(' '); }
    if (library.total) {
      said.push(t('{sent} of {total} sent.').replace('{sent}', library.sent).replace('{total}', library.total));
    } else {
      said.push(t('No photo sent yet.'));
    }
    if (library.held) {
      said.push(t('Waiting for your other machines to take what was sent: this iPhone would be full twice.'));
    } else if (library.waits === 'wifi') {
      said.push(t('Waiting for Wi-Fi.'));
    } else if (library.waits === 'room') {
      said.push(t('This iPhone has too little room left to copy one more: free some.'));
    }
    if (library.refused) { said.push(t('Not sent:') + ' ' + library.refused); }
    if (library.unread) {
      said.push(t('{n} could not be read, and are tried again the next time.').replace('{n}', library.unread));
    }
    return said.join(' ');
  }

  function rollFreed(free) {
    if (!free) { return ''; }
    if (free.state === 'reading') {
      return t('Reading them again and asking your machines: {n} of {all}.').replace('{n}', free.done).replace('{all}', free.of);
    }
    if (free.state === 'failed') { return free.why; }
    if (free.state === 'wifi') { return t('Waiting for Wi-Fi.'); }
    if (free.state !== 'done') { return ''; }
    const said = [];
    if (free.freed) {
      said.push(t('{n} left this iPhone, {bytes}.').replace('{n}', free.freed)
        .replace('{bytes}', free.bytes < 1e9 ? Math.ceil(free.bytes / 1e6) + ' ' + t('MB') : gigabytes(free.bytes)));
    } else if (free.refused) {
      said.push(t('Nothing was erased.'));
    } else {
      said.push(t('Nothing can leave this iPhone yet.'));
    }
    if (free.kept) { said.push(t('{n} stay: too few machines proved that they hold them.').replace('{n}', free.kept)); }
    if (free.waiting) { said.push(t('{n} wait for other machines to have them.').replace('{n}', free.waiting)); }
    if (free.more) { said.push(t('Press again for the {n} others.').replace('{n}', free.more)); }
    return said.join(' ');
  }

  function roll(host) {
    if (!host.roll || host.roll === rollShown) { return; }
    rollShown = host.roll;
    const library = JSON.parse(host.roll);
    $('st-roll').checked = library.on;
    const put = function (id, words) {
      $(id).hidden = !words;
      $(id).textContent = words;
    };
    put('st-roll-said', rollSentence(library));
    put('st-roll-freed', rollFreed(library.free));
    $('st-roll-allow').hidden = library.access !== 'none' && library.access !== 'some';
    $('st-roll-free').hidden = !library.total;
    $('st-roll-go').disabled = Boolean(library.free) && library.free.state === 'reading';
  }

  function rollButtons() {
    $('st-roll').addEventListener('change', function () { folderSetting('roll', $('st-roll').checked ? 'on' : 'off'); });
    $('st-roll-allow').addEventListener('click', function () { folderSetting('roll-allow', ''); });
    $('st-roll-go').addEventListener('click', function () { folderSetting('roll-free', $('st-roll-months').value); });
  }
