<?php

namespace Cases;

class OwnCallSpreadNamed
{
    private function link($attributes = "none", $badge = null, $color = 'primary', $label = null, $check = false)
    {
        return [$attributes, $badge, $color, $label, $check];
    }

    public function linkPublic($attributes, $badge = null, $label = null)
    {
        return [$attributes, $badge, $label];
    }

    public function run()
    {
        $args = ['attributes' => 'attrs', 'color' => 'red'];
        $more = ['badge' => 'b', 'attributes' => 'A'];
        return [
            $this->link(...$args, label: 'L', check: true),
            $this->linkPublic(...$more, label: 'X'),
            $this->link(...['x', 'y']),
            $this->link(...['label' => 'only']),
        ];
    }
}
