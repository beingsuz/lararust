<?php

namespace Cases;

use Cases\Translation\CreatesPendingElsewhere;

require_once __DIR__ . '/inc/pending_trait.php';

class TraitAnonClassNamespace
{
    use CreatesPendingElsewhere;

    public function run()
    {
        $p = $this->pendingOther('m');
        return [$p->toString(), (string) $p, get_parent_class($p)];
    }
}
