<?php

namespace App\Livewire\Probe;

use Livewire\Component;

class Host extends Component
{
    public int $round = 1;

    public function again()
    {
        $this->round++;
    }

    public function render()
    {
        return view('probe.host')->layout('probe.layout');
    }
}
