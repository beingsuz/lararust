<?php

namespace Cases;

use function Cases\Group\{on, trigger as fire};
use Cases\Group\{Tool as Kit};

require_once __DIR__ . '/inc/group_fns.php';

class GroupUse
{
    public function run()
    {
        return [on('a'), fire('b'), Kit::make()];
    }
}
