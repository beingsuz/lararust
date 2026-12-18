<?php

namespace Cases;

trait InnerConcern
{
}

trait OuterConcern
{
    use InnerConcern;
}

class UsesConcerns
{
    use OuterConcern;
}

class TraitRegistry
{
    public function run()
    {
        return [
            class_uses(UsesConcerns::class), class_uses(OuterConcern::class), class_uses(InnerConcern::class),
            trait_exists(OuterConcern::class), class_exists(OuterConcern::class), trait_exists(UsesConcerns::class),
        ];
    }
}
