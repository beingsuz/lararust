<?php

namespace Cases;

use Cases\Traits\OuterDate;

require_once __DIR__ . '/inc/nested_traits.php';

class NestedTraitDate
{
    use OuterDate;
}

class NestedTraits
{
    public function run()
    {
        return [NestedTraitDate::known(), NestedTraitDate::other(), NestedTraitDate::hasMacroLike('known')];
    }
}
