  // Space used (settings.usage, from the last round's usage.state): what this
  // machine holds for other accounts against its pledge, and what this
  // account keeps against what it may. Two <meter>, no drawing.
  function usageMeter(id, used, whole) {
    const meter = $(id);
    meter.max = Math.max(1, whole);
    meter.value = Math.min(used, Math.max(1, whole));
  }
  function showUsage(usage) {
    const card = $('st-usage');
    card.hidden = false;
    balanceOf = usage;
    showBalance();
    $('st-usage-said').textContent = usage ? '' : t('The figures appear after the first round.');
    $('st-usage-hosting').hidden = !usage || !usage.pledged;
    $('st-usage-own').hidden = !usage;
    if (!usage) {
      $('st-usage-hosting-label').textContent = '';
      $('st-usage-own-label').textContent = '';
      return;
    }
    const hosting = usage.accountsHosted === 1
      ? t('For others: {held} of {pledged} offered, for one other account')
      : t('For others: {held} of {pledged} offered, for {count} other accounts');
    $('st-usage-hosting-label').textContent = usage.pledged
      ? hosting.replace('{held}', gigabytes(usage.heldForOthers))
        .replace('{pledged}', gigabytes(usage.pledged)).replace('{count}', usage.accountsHosted)
      : t('This machine offers no space to others.');
    usageMeter('st-usage-hosting', usage.heldForOthers, usage.pledged);
    $('st-usage-own-label').textContent = t('Your files: {used} of {allowed} this account may use')
      .replace('{used}', gigabytes(usage.ownUsed)).replace('{allowed}', gigabytes(usage.ownAllowed));
    usageMeter('st-usage-own', usage.ownUsed, usage.ownAllowed);
  }
