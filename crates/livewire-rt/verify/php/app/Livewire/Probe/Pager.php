<?php

namespace App\Livewire\Probe;

use Illuminate\Pagination\LengthAwarePaginator;
use Livewire\Component;
use Livewire\WithPagination;

class Pager extends Component
{
    use WithPagination;

    public function render()
    {
        $page = $this->getPage();
        $items = collect(range(1, 35));
        $rows = new LengthAwarePaginator($items->forPage($page, 10)->values(), 35, 10, $page);

        return view('probe.pager', ['rows' => $rows, 'page' => $page])->layout('probe.layout');
    }
}
