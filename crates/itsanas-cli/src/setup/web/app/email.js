  // The account's email address (/api/email): read when the section opens. What
  // binds or removes one is a job, since a window asks who is there first.
  function showEmail(reply) {
    $('st-email-now').textContent = !reply.address ? t('No address.')
      : reply.address + ' \u00b7 ' + (reply.verified ? t('verified') : t('waiting for its code'));
    $('st-email-remove').hidden = !reply.address;
    $('st-email-code-box').hidden = !reply.address || reply.verified;
  }

  async function email(action, typed) {
    const line = $('st-email-said');
    const done = busy(line);
    let reply;
    try {
      reply = await api(action ? 'POST' : 'GET', '/api/email', action ? { action: action, typed: typed || '' } : undefined);
    } catch (e) { done(); line.textContent = e.message; return; }
    done();
    if (reply.started) {
      line.textContent = t('A window asks who you are.');
      await followJob(line);
      const came = line.textContent;
      try { showEmail(await api('GET', '/api/email')); } catch (e) { /* what the job came to is said */ }
      line.textContent = came;
      return;
    }
    showEmail(reply);
    if (action === 'confirm') { $('st-email-code').value = ''; }
    line.textContent = said(reply.said || '');
  }

  function setupEmail() {
    $('st-g-account').addEventListener('toggle', function () { if ($('st-g-account').open) { email(); } });
    $('st-email-set').addEventListener('click', function () { email('set', $('st-email').value); });
    $('st-email-confirm').addEventListener('click', function () { email('confirm', $('st-email-code').value); });
    $('st-email-remove').addEventListener('click', function () { email('remove'); });
  }
