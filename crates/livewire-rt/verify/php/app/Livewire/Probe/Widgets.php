<?php

namespace App\Livewire\Probe;

use Livewire\Component;

class Widgets extends Component
{
    public function render()
    {
        return view('probe.widgets')->layout('probe.layout');
    }
}
